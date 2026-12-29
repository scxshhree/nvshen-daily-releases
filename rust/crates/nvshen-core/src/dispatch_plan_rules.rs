//! Immutable client-rule parsing. Refresh mode hints prove neither permission nor debit.
use super::{digest, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const CONFIG_SHA256: &str =
    "fad7872b1871155e37d7383c94f8228131d763460d54c8d6e506abe9d0db234e";
pub(crate) const MAX_QUEST_METADATA: u8 = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Requirement {
    Star { minimum: u8, count: u8 },
    Camp { camp: u8, count: u8 },
}
impl Requirement {
    pub(crate) fn count(&self) -> u8 {
        match self { Self::Star { count, .. } | Self::Camp { count, .. } => *count }
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OrderRule {
    pub(super) id: u32,
    pub(super) name: String,
    pub(super) quality: u8,
    pub(super) limit_num: u8,
    pub(super) need_time: u32,
    pub(super) award: Vec<[u32; 2]>,
    pub(super) condition: Vec<u32>,
    pub(super) expend: Vec<[u32; 2]>,
}
impl OrderRule {
    pub(crate) fn diamond(&self) -> bool {
        self.award.iter().any(|row| row[0] == 3)
    }
    pub(crate) fn expected_award(&self) -> &[[u32; 2]] {
        &self.award
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RefreshRule {
    vip_lev: u16,
    all_times: u32,
    expend: Vec<[u32; 2]>,
    free_times: u8,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuickCost {
    min: u32,
    max: u32,
    gold: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Constants {
    refresh_cost: Vec<[u32; 2]>,
    discount: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    schema: u8,
    orders: BTreeMap<u32, OrderRule>,
    conditions: BTreeMap<u32, Vec<(String, u8, u8)>>,
    partners: BTreeMap<u32, u8>,
    refresh: BTreeMap<u16, RefreshRule>,
    #[serde(rename = "quickCost")]
    quick_cost: BTreeMap<u32, QuickCost>,
    constants: Constants,
    #[serde(rename = "sourceHashes")]
    source_hashes: BTreeMap<String, String>,
}
pub(crate) struct Rules {
    export: Export,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RefreshHint {
    Free,
    Ticket,
    Diamonds(u32),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RefreshExpectation {
    pub(crate) free_used: u8,
    pub(crate) nonfree_used: u32,
    pub(crate) tickets_consumed: u32,
    pub(crate) configured_diamonds: u32,
}
impl RefreshHint {
    pub(crate) fn expectation(self, free_used: u8, nonfree_used: u32) -> Result<RefreshExpectation> {
        let mut expected = RefreshExpectation {
            free_used,
            nonfree_used,
            tickets_consumed: 0,
            configured_diamonds: 0,
        };
        match self {
            Self::Free => expected.free_used = free_used.checked_add(1)
                .ok_or("Native free-refresh counter cannot increase")?,
            Self::Ticket => {
                expected.nonfree_used = nonfree_used.checked_add(1)
                    .ok_or("Native nonfree-refresh counter cannot increase")?;
                expected.tickets_consumed = 1;
            }
            Self::Diamonds(amount) => {
                expected.nonfree_used = nonfree_used.checked_add(1)
                    .ok_or("Native nonfree-refresh counter cannot increase")?;
                expected.configured_diamonds = amount;
            }
        }
        Ok(expected)
    }
}
impl Rules {
    pub(crate) fn from_pinned(raw: &[u8]) -> Result<Self> {
        if raw.len() != 40_560 || digest(raw) != CONFIG_SHA256 {
            return Err("Pinned dispatch client configuration changed".into());
        }
        let export: Export = serde_json::from_slice(raw)
            .map_err(|_| "Dispatch client configuration schema changed")?;
        let rules = Self { export };
        rules.validate()?;
        Ok(rules)
    }
    fn validate(&self) -> Result<()> {
        let data = &self.export;
        if data.schema != 1 || data.orders.len() != 86 || data.conditions.len() != 15
            || data.partners.len() != 119 || data.refresh.len() != 16
            || data.constants.refresh_cost != [[10002, 1]] || data.constants.discount != 900
            || data.source_hashes != BTreeMap::from([
                ("src_lua\\config\\shipping_data.lua".into(),
                 "f575fe46ac0ec648ee2606409a12852fdc0fcfc29ca071b64ffca673ed93f85e".into()),
                ("src_lua\\config\\partner_data.lua".into(),
                 "bee8b2850bd6628c007fbf662671c66719728a5c8624a6822af9cba0137f1244".into()),
            ])
            || data.partners.iter().any(|(bid, camp)| *bid == 0 || !(1..=5).contains(camp))
            || data.quick_cost.len() != 6
            || data.quick_cost.iter().any(|(key, row)| *key != row.min || row.min > row.max || row.gold > 60)
        {
            return Err("Pinned dispatch export provenance or constants are invalid".into());
        }
        for (&id, row) in &data.orders {
            if id != row.id || id == 0 || row.name.is_empty() || row.quality > 5
                || !(1..=5).contains(&row.limit_num) || row.need_time == 0
                || row.expend != [[7, 2000]] || row.award.is_empty()
                || row.award.iter().any(|row| row[0] == 0 || row[1] == 0)
                || row.condition.is_empty() || row.condition.len() > 4
                || row.condition.iter().copied().collect::<BTreeSet<_>>().len() != row.condition.len()
            {
                return Err("Invalid dispatch order configuration".into());
            }
            self.requirements(row)?;
        }
        for vip in 0..16 {
            let row = data.refresh.get(&vip).ok_or("Unknown dispatch VIP rule")?;
            if row.vip_lev != vip || row.all_times != 9999 || row.expend != [[3,30]]
                || row.free_times != 2 {
                return Err("Dispatch native refresh rules changed".into());
            }
        }
        Ok(())
    }
    pub(crate) fn order(&self, bid: u32) -> Result<&OrderRule> {
        self.export.orders.get(&bid).ok_or("Unknown dispatch order BID".into())
    }
    pub(super) fn into_orders(self) -> impl Iterator<Item = OrderRule> {
        self.export.orders.into_values()
    }
    pub(crate) fn requirements(&self, order: &OrderRule) -> Result<Vec<Requirement>> {
        let mut selected = Vec::new();
        for condition in &order.condition {
            let rows = self.export.conditions.get(condition)
                .filter(|rows| !rows.is_empty()).ok_or("Unknown dispatch condition")?;
            for (kind, value, count) in rows {
                if !(1..=5).contains(count) { return Err("Invalid dispatch condition count".into()); }
                selected.push(match kind.as_str() {
                    "partner_star" if *value > 0 => Requirement::Star { minimum:*value, count:*count },
                    "partner_camp_type" if (1..=5).contains(value) =>
                        Requirement::Camp { camp:*value, count:*count },
                    _ => return Err("Unsupported dispatch condition kind".into()),
                });
            }
        }
        if selected.is_empty() || selected.len() > 4 {
            return Err("Dispatch condition coverage exceeds the pinned rule bound".into());
        }
        Ok(selected)
    }
    pub(crate) fn camp(&self, bid: u32) -> Result<u8> {
        self.export.partners.get(&bid).copied().ok_or("Owned partner BID lacks a pinned camp".into())
    }
    pub(crate) fn intelligence(&self, activity: u8) -> Result<u32> {
        match activity {
            0 => Ok(2000),
            1 => Ok(2000 * self.export.constants.discount / 1000),
            _ => Err("Invalid dispatch activity status".into()),
        }
    }
    pub(crate) fn refresh_hint(
        &self, vip: u16, free_used: u8, nonfree_used: u32, tickets: u32,
    ) -> Result<Option<RefreshHint>> {
        let rule = self.export.refresh.get(&vip).ok_or("Unknown current native VIP")?;
        if free_used < rule.free_times { return Ok(Some(RefreshHint::Free)); }
        if tickets >= 1 { return Ok(Some(RefreshHint::Ticket)); }
        if nonfree_used < rule.all_times { return Ok(Some(RefreshHint::Diamonds(30))); }
        Ok(None)
    }
}
