//! A manual tier is an exact native reward choice, not permission to send.
use super::*;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ManualActivityTier {
    pub bid: u32,
    pub aim: u32,
}

impl ManualActivityTier {
    pub(crate) fn accepts(self, event: &Event) -> bool {
        self.read_command().is_some()
            && self.bid == event.bid
            && event.camp > 0
            && matches!(
                (event.bid, event.panel, event.cli),
                (97006, 112, 15) | (97060, 106, 54)
            )
    }

    pub(crate) fn read_command(self) -> Option<u16> {
        let cfg = reward_tiers();
        match self.bid {
            97006 if cfg.aili.iter().any(|tier| tier.id == self.aim) => Some(25401),
            97060
                if u8::try_from(self.aim).is_ok()
                    && cfg.treasure.iter().any(|row| row.tier.id == self.aim) =>
            {
                Some(30801)
            }
            _ => None,
        }
    }

    pub(crate) fn level(self, page: &Value) -> Result<Option<u32>> {
        match self.read_command() {
            Some(25401) => Ok(None),
            Some(30801) => Ok(Some(number(page, "holiday_lev")?)),
            _ => Err(bad()),
        }
    }

    fn exact(self, level: Option<u32>) -> Result<ExactTier> {
        let target = match (self.bid, level) {
            (97006, None) => ExactTier::AiliTrial { aim: self.aim },
            (97060, Some(level)) => ExactTier::TreasureDial {
                aim: self.aim,
                level,
            },
            _ => return Err(bad()),
        };
        target.config()?;
        Ok(target)
    }

    pub(crate) fn command_values(self) -> Result<(u16, Value)> {
        match self.read_command() {
            Some(25401) => Ok((25403, json!({}))),
            Some(30801) => Ok((30804, json!({"id": self.aim}))),
            _ => Err(bad()),
        }
    }

    pub(crate) fn proposals(self, page: &Value) -> Result<Vec<Proposal>> {
        let Some(plan) = select(self.bid, self.aim, page)? else {
            return Ok(Vec::new());
        };
        let (command, values) = self.command_values()?;
        let query = self.read_command().ok_or_else(bad)?;
        let route = Route::ManualTier {
            bid: self.bid,
            aim: self.aim,
        };
        Ok(vec![claim(
            route,
            command,
            values,
            query,
            json!({}),
            page,
            plan.expected,
            plan.awards,
            None,
        )])
    }

    pub(crate) fn same_page(self, actual: &Value, before: &Value) -> Result<()> {
        self.exact(self.level(before)?)?.same_page(actual, before)
    }

    pub(crate) fn verify_ack_payload(self, before: &Value, ack: &Value) -> Result<bool> {
        let plan = select(self.bid, self.aim, before)?.ok_or_else(bad)?;
        plan.target.verify_ack(ack, before, &plan.expected)
    }

    pub(crate) fn verify_after(self, before: &Value, after: &Value) -> Result<()> {
        let plan = select(self.bid, self.aim, before)?.ok_or_else(bad)?;
        plan.target.same_page(after, &plan.expected)
    }
}

#[derive(Deserialize)]
pub(crate) struct ActivityRewardTiers {
    pub(crate) aili: Vec<ProgressTier>,
    pub(crate) treasure: Vec<DialTier>,
}

#[derive(Deserialize)]
pub(crate) struct ProgressTier {
    pub(crate) id: u32,
    pub(crate) progress: u32,
    pub(crate) rewards: Vec<[u32; 2]>,
}

#[derive(Deserialize)]
pub(crate) struct DialTier {
    #[serde(flatten)]
    pub(crate) tier: ProgressTier,
    pub(crate) level: [u32; 2],
}

pub(crate) fn reward_tiers() -> &'static ActivityRewardTiers {
    static TIERS: std::sync::OnceLock<ActivityRewardTiers> = std::sync::OnceLock::new();
    TIERS.get_or_init(|| {
        // Client HolidayBossData.data_reward_info and HolidayGemstoneDialData.data_score_award.
        serde_json::from_str(include_str!("../../../data/activity-reward-tiers.json"))
            .expect("public activity reward tier configuration")
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExactTier {
    AiliTrial { aim: u32 },
    TreasureDial { aim: u32, level: u32 },
}

impl ExactTier {
    fn config(self) -> Result<&'static ProgressTier> {
        let cfg = reward_tiers();
        match self {
            Self::AiliTrial { aim } => cfg.aili.iter().find(|tier| tier.id == aim).ok_or_else(bad),
            Self::TreasureDial { aim, level } if u8::try_from(aim).is_ok() => {
                let mut rows = cfg.treasure.iter().filter(|row| {
                    row.tier.id == aim && (row.level[0]..=row.level[1]).contains(&level)
                });
                let row = rows.next().ok_or_else(bad)?;
                if rows.next().is_some() {
                    return Err(bad());
                }
                Ok(&row.tier)
            }
            _ => Err(bad()),
        }
    }

    fn same_page(self, actual: &Value, expected: &Value) -> Result<()> {
        let mut actual = actual.clone();
        let mut expected = expected.clone();
        match self {
            Self::AiliTrial { .. } => {
                actual["award_info"] = aili_page(&actual)?;
                expected["award_info"] = aili_page(&expected)?;
            }
            Self::TreasureDial { .. } => {
                actual["award_list"] = treasure_page(&actual)?;
                expected["award_list"] = treasure_page(&expected)?;
            }
        }
        if actual != expected {
            return Err(bad());
        }
        Ok(())
    }

    fn verify_ack(self, value: &Value, before: &Value, expected: &Value) -> Result<bool> {
        match self {
            Self::AiliTrial { .. } => {
                let accepted = status(value, "code", 1)? == 1;
                let reference = if accepted { expected } else { before };
                if aili_page(value)? != aili_page(reference)? {
                    return Err(bad());
                }
                Ok(accepted)
            }
            Self::TreasureDial { .. } => Ok(status(value, "result", 1)? == 1),
        }
    }
}

fn aili_rows(data: &Value) -> Result<BTreeMap<u32, Value>> {
    if array(data, "award_info")?.len() > 1000 {
        return Err(bad());
    }
    rows(data, "award_info", "award_id", 1)
}

fn aili_page(data: &Value) -> Result<Value> {
    Ok(Value::Array(aili_rows(data)?.into_values().collect()))
}

fn treasure_rows(data: &Value) -> Result<BTreeMap<u32, Value>> {
    if array(data, "award_list")?.len() > 1000 {
        return Err(bad());
    }
    let rows = rows(data, "award_list", "id", 1)?;
    for row in rows.values() {
        status(row, "status", 2)?;
    }
    Ok(rows)
}

fn treasure_page(data: &Value) -> Result<Value> {
    Ok(Value::Array(treasure_rows(data)?.into_values().collect()))
}

struct TierPlan {
    target: ExactTier,
    awards: BTreeMap<u32, u64>,
    expected: Value,
}

fn select(bid: u32, aim: u32, page: &Value) -> Result<Option<TierPlan>> {
    let mut expected = page.clone();
    let target = match bid {
        97006 => {
            let target = ExactTier::AiliTrial { aim };
            let config = target.config()?;
            let tiers = &reward_tiers().aili;
            let claims = aili_rows(page)?;
            if claims
                .keys()
                .any(|id| !tiers.iter().any(|tier| tier.id == *id))
            {
                return Err(bad());
            }
            let score = number(page, "score")?;
            let next = tiers.iter().find(|tier| !claims.contains_key(&tier.id));
            if next.is_none_or(|tier| tier.id != aim) || score < config.progress {
                return Ok(None);
            }
            expected["award_info"]
                .as_array_mut()
                .ok_or_else(bad)?
                .push(json!({ "award_id": aim }));
            target
        }
        97060 => {
            let level = number(page, "holiday_lev")?;
            let progress = number(page, "num")?;
            let target = ExactTier::TreasureDial { aim, level };
            let config = target.config()?;
            let claims = treasure_rows(page)?;
            if claims.get(&aim).is_none_or(|row| row["status"] != 1) || progress < config.progress {
                return Ok(None);
            }
            let row = expected["award_list"]
                .as_array_mut()
                .ok_or_else(bad)?
                .iter_mut()
                .find(|row| row["id"] == aim)
                .ok_or_else(bad)?;
            row["status"] = json!(2);
            target
        }
        _ => return Err(bad()),
    };
    let config = target.config()?;
    let items: Vec<_> = config
        .rewards
        .iter()
        .map(|[id, count]| json!({"id": id, "count": count}))
        .collect();
    if items.is_empty() {
        return Err(bad());
    }
    Ok(Some(TierPlan {
        target,
        awards: awards(&items, "id", "count")?,
        expected,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_tier_aili_sends_empty_body_and_checks_exact_new_award_as_a_set() {
        let page = json!({"order": 2, "score": 2000, "rank": 1, "count": 1,
            "buy_count": 0, "hp_per": 42000, "award_info": [{"award_id": 2}, {"award_id": 1}]});
        assert!(select(97006, 4, &page).unwrap().is_none());
        let plan = select(97006, 3, &page).unwrap().unwrap();
        assert_eq!(plan.target.config().unwrap().progress, 1500);
        assert_eq!(plan.awards, BTreeMap::from([(39407, 2)]));
        assert_eq!(
            ManualActivityTier { bid: 97006, aim: 3 }
                .command_values()
                .unwrap(),
            (25403, json!({}))
        );

        let mut actual = page.clone();
        actual["award_info"] = json!([{"award_id": 3}, {"award_id": 1}, {"award_id": 2}]);
        assert!(plan.target.same_page(&actual, &plan.expected).is_ok());
        assert!(plan
            .target
            .verify_ack(
                &json!({"code": 1, "award_info": actual["award_info"]}),
                &page,
                &plan.expected
            )
            .unwrap());
        assert!(!plan
            .target
            .verify_ack(
                &json!({"code": 0, "award_info": page["award_info"]}),
                &page,
                &plan.expected
            )
            .unwrap());
        actual["award_info"][0]["award_id"] = json!(4);
        assert!(plan.target.same_page(&actual, &plan.expected).is_err());
        assert!(plan
            .target
            .verify_ack(
                &json!({"code": 1, "award_info": actual["award_info"]}),
                &page,
                &plan.expected
            )
            .is_err());
        actual["award_info"] =
            json!([{"award_id": 3}, {"award_id": 2}, {"award_id": 1}, {"award_id": 4}]);
        assert!(plan.target.same_page(&actual, &plan.expected).is_err());
    }

    #[test]
    fn manual_tier_dial_keeps_selected_id_and_level_even_if_another_tier_is_ready() {
        let mut page = json!({"num": 20, "gold": 0, "is_free": 0, "holiday_lev": 10,
            "left_diamond_cnt": 3, "award_list": [{"id": 1, "status": 1}, {"id": 2, "status": 1}]});
        let plan = select(97060, 2, &page).unwrap().unwrap();
        assert_eq!(plan.target, ExactTier::TreasureDial { aim: 2, level: 10 });
        assert_eq!(
            ManualActivityTier { bid: 97060, aim: 2 }
                .command_values()
                .unwrap(),
            (30804, json!({"id": 2}))
        );
        assert_eq!(
            plan.expected["award_list"],
            json!([{"id":1,"status":1},{"id":2,"status":2}])
        );
        assert!(plan
            .target
            .verify_ack(&json!({"result":1}), &page, &plan.expected)
            .unwrap());
        assert!(plan
            .target
            .verify_ack(&json!({"code":1}), &page, &plan.expected)
            .is_err());
        assert!(plan.target.same_page(&plan.expected, &page).is_err());

        page["holiday_lev"] = json!(11);
        assert_ne!(
            select(97060, 2, &page).unwrap().unwrap().target,
            plan.target
        );
        let mut opposite = plan.expected.clone();
        opposite["award_list"] = json!([{"id":2,"status":1},{"id":1,"status":2}]);
        assert!(plan.target.same_page(&opposite, &plan.expected).is_err());
        page["num"] = json!(4);
        assert!(select(97060, 1, &page).unwrap().is_none());
    }

    #[test]
    fn manual_tier_stage_rejects_foreign_event_or_changed_level() {
        let mut page = json!({"num":20,"gold":0,"is_free":0,"holiday_lev":10,"left_diamond_cnt":3,
            "award_list":[{"id":1,"status":1},{"id":2,"status":1}]});
        let mut stage = Stage {
            route: Route::ManualTier { bid: 97060, aim: 2 },
            phase: Phase::Single,
            event: Some(Event {
                bid: 97060,
                camp: 7,
                panel: 106,
                cli: 54,
                remain: 20,
                raw: Value::Null,
            }),
            child: json!({"manualLevel":10}),
        };
        let plans = stage.manual_proposals(&page).unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].values, json!({"id":2}));
        page["holiday_lev"] = json!(11);
        assert!(stage.manual_proposals(&page).is_err());
        page["holiday_lev"] = json!(10);
        stage.event.as_mut().unwrap().panel = 107;
        assert!(stage.manual_proposals(&page).is_err());
        stage.event.as_mut().unwrap().panel = 106;
        stage.event.as_mut().unwrap().remain = 0;
        assert!(stage.manual_proposals(&page).is_err());
    }
}
