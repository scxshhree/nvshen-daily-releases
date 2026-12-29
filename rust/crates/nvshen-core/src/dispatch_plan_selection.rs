//! Pure owned-roster selection over the existing complete dispatch State.
use super::{rules::{Requirement, Rules}, Mode, Plan, Preference, Remaining, Result};
use crate::free_rewards::dispatch_claim_native::State;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Partner {
    id: u32,
    star: u8,
    camp: u8,
    power: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnedRoster {
    rows: Vec<Partner>,
}
impl OwnedRoster {
    // The future adapter must supply a complete decoded current 11000, not public-profile heroes.
    pub(crate) fn from_current_owned(value: &Value, rules: &Rules) -> Result<Self> {
        let rows = value.get("partners").and_then(Value::as_array)
            .filter(|rows| !rows.is_empty() && rows.len() <= usize::from(u16::MAX))
            .ok_or("Current owned roster is missing or exceeds the native array")?;
        let mut seen = BTreeSet::new();
        let mut selected = Vec::new();
        for value in rows {
            let row = value.as_object().ok_or("Malformed owned partner")?;
            let id = integer(row, "partner_id")?;
            let bid = integer(row, "bid")?;
            if id == 0 || bid == 0 || !seen.insert(id) {
                return Err("Owned partner identity is zero or duplicated".into());
            }
            selected.push(Partner {
                id,
                star: u8::try_from(integer(row, "star")?).map_err(|_| "Invalid native partner star")?,
                camp: rules.camp(bid)?,
                power: integer(row, "power")?,
            });
        }
        selected.sort_by_key(|row| row.id);
        Ok(Self { rows: selected })
    }
    pub(crate) fn without_selected(&self, ids: &[u32]) -> Result<Self> {
        let selected = ids.iter().copied().collect::<BTreeSet<_>>();
        if selected.len() != ids.len()
            || selected.iter().any(|id| !self.rows.iter().any(|row| row.id == *id)) {
            return Err("Preview selected a duplicate or nonowned partner".into());
        }
        Ok(Self {
            rows: self.rows.iter().filter(|row| !selected.contains(&row.id)).cloned().collect(),
        })
    }
}
fn integer(row: &Map<String, Value>, key: &str) -> Result<u32> {
    row.get(key).and_then(Value::as_u64).and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| format!("Invalid owned partner {key}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    order_id: u32,
    order_bid: u32,
    partner_ids: Vec<u32>,
    intelligence: u32,
    expected_award: Vec<[u32; 2]>,
}
impl Selection {
    pub(crate) fn order_id(&self) -> u32 { self.order_id }
    pub(crate) fn order_bid(&self) -> u32 { self.order_bid }
    pub(crate) fn partner_ids(&self) -> &[u32] { &self.partner_ids }
    pub(crate) fn intelligence(&self) -> u32 { self.intelligence }
    pub(crate) fn expected_award(&self) -> &[[u32; 2]] { &self.expected_award }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Disabled,
    NoEligible { refreshable_unaccepted: bool },
    InsufficientIntelligence { required: u32, available: u32 },
    NoFeasibleTeam,
    Assignment(Selection),
}
impl Decision {
    pub(crate) fn may_consider_refresh(&self) -> bool {
        matches!(self, Self::NoEligible { refreshable_unaccepted: true })
    }
}

pub(crate) fn next(
    plan: &Plan,
    remaining: &Remaining,
    state: &State,
    roster: &OwnedRoster,
    rules: &Rules,
    intelligence: u32,
    activity: u8,
    preview_used: &BTreeSet<u32>,
) -> Result<Decision> {
    if !plan.owns_remaining(remaining)
        || remaining.assignments() > plan.remaining().assignments()
        || remaining.refreshes() > plan.remaining().refreshes()
        || match (plan.remaining().gold(), remaining.gold()) {
            (Some(_), None) => true,
            (Some(maximum), Some(value)) => value > maximum,
            _ => false,
        }
    {
        return Err("Dispatch remainder does not belong within the captured plan".into());
    }
    if !plan.phases().assign || remaining.assignments() == 0 {
        return Ok(Decision::Disabled);
    }
    let options = plan.options();
    let mut candidates = Vec::new();
    let mut refreshable = false;
    let mut used = BTreeSet::new();
    let mut seen = BTreeSet::new();
    if state.order_list.len() > usize::from(u16::MAX) {
        return Err("Dispatch state exceeds the native order array".into());
    }
    for order in &state.order_list {
        if order.order_id == 0 || order.order_bid == 0 || !(1..=3).contains(&order.status)
            || order.assign_ids.len() > usize::from(u16::MAX)
            || !seen.insert(order.order_id) {
            return Err("Dispatch state has an invalid or repeated order".into());
        }
        for partner in &order.assign_ids {
            if partner.partner_id == 0 || !used.insert(partner.partner_id) {
                return Err("Dispatch state has an invalid or repeated assigned partner".into());
            }
        }
        if order.status != 1 || preview_used.contains(&order.order_id) { continue; }
        let rule = rules.order(order.order_bid)?;
        refreshable = true;
        let maintenance = plan.mode() == Mode::Maintenance;
        if !maintenance && (options.blocked.contains(&order.order_bid)
            || !options.effective_want.is_empty()
                && !options.effective_want.contains(&order.order_bid)) {
            continue;
        }
        if rule.quality == 5 || rule.quality >= plan.effective_minimum()
            && (rule.diamond() || !plan.effective_only_diamond()) {
            candidates.push((!rule.diamond(), std::cmp::Reverse(rule.quality), order.order_id, order, rule));
        }
    }
    if candidates.is_empty() {
        return Ok(Decision::NoEligible { refreshable_unaccepted: refreshable });
    }
    let cost = rules.intelligence(activity)?;
    if intelligence < cost {
        return Ok(Decision::InsufficientIntelligence { required:cost, available:intelligence });
    }
    candidates.sort_by_key(|row| (row.0, row.1, row.2));
    for (_, _, _, order, rule) in candidates {
        let requirements = rules.requirements(rule)?;
        if let Some(partner_ids) = team(
            roster, &requirements, rule.limit_num, &used, plan.effective_preference(),
        )? {
            return Ok(Decision::Assignment(Selection {
                order_id: order.order_id,
                order_bid: order.order_bid,
                partner_ids,
                intelligence: cost,
                expected_award: rule.expected_award().to_vec(),
            }));
        }
    }
    Ok(Decision::NoFeasibleTeam)
}

pub(super) fn team(
    roster: &OwnedRoster,
    requirements: &[Requirement],
    need: u8,
    used: &BTreeSet<u32>,
    preference: Preference,
) -> Result<Option<Vec<u32>>> {
    if !(1..=5).contains(&need) || requirements.is_empty() || requirements.len() > 4
        || requirements.iter().any(|row| match row {
            Requirement::Star { minimum, count } => *minimum == 0 || !(1..=5).contains(count),
            Requirement::Camp { camp, count } => !(1..=5).contains(camp) || !(1..=5).contains(count),
        }) {
        return Err("Invalid exact dispatch team requirements".into());
    }
    if requirements.iter().any(|row| row.count() > need) { return Ok(None); }
    let mut rows = Vec::new();
    for row in &roster.rows {
        if used.contains(&row.id) { continue; }
        let coverage: Vec<_> = requirements.iter().map(|requirement| u8::from(match requirement {
            Requirement::Star { minimum, .. } => row.star >= *minimum,
            Requirement::Camp { camp, .. } => row.camp == *camp,
        })).collect();
        let score = match preference {
            Preference::PowerAsc => i64::from(row.power),
            Preference::PowerDesc => -i64::from(row.power),
            Preference::StarAsc => i64::from(row.star),
        };
        rows.push((score, row.id, coverage));
    }
    rows.sort();
    let targets: Vec<_> = requirements.iter().map(Requirement::count).collect();
    let mut retained = BTreeMap::<Vec<u8>, u8>::new();
    let mut dp = BTreeMap::from([((0u8, vec![0u8; requirements.len()]), (0i64, Vec::<u32>::new()))]);
    for (score, id, coverage) in rows {
        // At most need equal-coverage partners can appear in any team; later ones are dominated.
        let count = retained.entry(coverage.clone()).or_default();
        if *count >= need { continue; }
        *count += 1;
        for ((size, counts), (total, ids)) in dp.clone() {
            if size >= need { continue; }
            let updated = counts.iter().zip(&coverage).zip(&targets)
                .map(|((&count, &add), &limit)| limit.min(count + add)).collect::<Vec<_>>();
            let mut chosen = ids;
            chosen.push(id);
            let candidate = (total + score, chosen);
            let key = (size + 1, updated);
            if dp.get(&key).is_none_or(|current| candidate < *current) {
                dp.insert(key, candidate);
            }
        }
    }
    Ok(dp.remove(&(need, targets)).map(|(_, ids)| ids))
}
