use super::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Identity(pub u32, pub String);
impl Identity {
    pub(crate) fn validate(&self) -> Result<()> {
        if self.0 == 0
            || self.1.is_empty()
            || self.1.len() > 256
            || !self.1.is_ascii()
            || self.1.chars().any(char::is_control)
        {
            return Err(Error::Custody);
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Slot {
    pub slot_id: u8,
    pub fish_id: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Wearer {
    pub partner_id: u32,
    pub fishing_list: Vec<Slot>,
    pub fishing_ext_list: Vec<Slot>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Equipment {
    pub list: Vec<Wearer>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Parts {
    pub ordinary: BTreeMap<u8, u32>,
    pub extension: BTreeMap<u8, u32>,
}
pub(crate) type Layout = BTreeMap<u32, Parts>;
pub(crate) type Operation = [u32; 3];

impl Equipment {
    pub(crate) fn layout(&self) -> Result<Layout> {
        if self.list.len() > 4096 {
            return Err(Error::Mismatch);
        }
        let mut result = Layout::new();
        let mut seen = BTreeSet::new();
        for row in &self.list {
            if row.partner_id == 0 || !seen.insert(row.partner_id) {
                return Err(Error::Mismatch);
            }
            let parse = |items: &[Slot]| -> Result<BTreeMap<u8, u32>> {
                let mut all = BTreeSet::new();
                let mut slots = BTreeMap::new();
                for item in items {
                    if !(1..=16).contains(&item.slot_id) || !all.insert(item.slot_id) {
                        return Err(Error::Mismatch);
                    }
                    if item.fish_id != 0 {
                        slots.insert(item.slot_id, item.fish_id);
                    }
                }
                Ok(slots)
            };
            let parts = Parts {
                ordinary: parse(&row.fishing_list)?,
                extension: parse(&row.fishing_ext_list)?,
            };
            if !parts.ordinary.is_empty() || !parts.extension.is_empty() {
                result.insert(row.partner_id, parts);
            }
        }
        Ok(result)
    }
}
pub(crate) fn changed(layout: &Layout, op: Operation) -> Result<Layout> {
    let [pid, slot, fish] = op;
    if pid == 0 || !(1..=8).contains(&slot) || fish > u32::from(u16::MAX) {
        return Err(Error::Selection);
    }
    let mut next = layout.clone();
    let parts = next.entry(pid).or_default();
    parts.ordinary.remove(&(slot as u8));
    if fish != 0 {
        parts.ordinary.insert(slot as u8, fish);
    }
    if parts.ordinary.is_empty() && parts.extension.is_empty() {
        next.remove(&pid);
    }
    Ok(next)
}
// Python json.dumps(sort_keys=True) sorts numeric-string keys lexically and uses spaces.
pub(crate) fn canonical(layout: &Layout) -> String {
    let mut object = serde_json::Map::new();
    for (pid, row) in layout {
        if row.ordinary.is_empty() && row.extension.is_empty() {
            continue;
        }
        let slots = |rows: &BTreeMap<u8, u32>| -> Value {
            Value::Object(
                rows.iter()
                    .map(|(slot, fish)| (slot.to_string(), json!(fish)))
                    .collect(),
            )
        };
        object.insert(
            pid.to_string(),
            json!({"fishing_list":slots(&row.ordinary),"fishing_ext_list":slots(&row.extension)}),
        );
    }
    fn legacy(v: &Value) -> String {
        match v {
            Value::Object(map) => format!(
                "{{{}}}",
                map.iter()
                    .collect::<BTreeMap<_, _>>()
                    .into_iter()
                    .map(|(k, v)| format!("{}: {}", serde_json::to_string(k).unwrap(), legacy(v)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Value::Array(rows) => format!(
                "[{}]",
                rows.iter().map(legacy).collect::<Vec<_>>().join(", ")
            ),
            _ => v.to_string(),
        }
    }
    legacy(&Value::Object(object))
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Partner {
    pub partner_id: u32,
    pub star: u8,
    pub power: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LibraryRow {
    pub fish_id: u16,
    pub star: u8,
    pub wear_num: u8,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    pub identity: Identity,
    pub partners: Vec<Partner>,
    pub library: Vec<LibraryRow>,
    pub equipment: Equipment,
}
impl Snapshot {
    pub(crate) fn validate(&self, rules: &Rules) -> Result<()> {
        self.identity.validate()?;
        let mut ids = BTreeSet::new();
        for partner in &self.partners {
            if partner.partner_id == 0 || !ids.insert(partner.partner_id) {
                return Err(Error::Mismatch);
            }
        }
        let mut fishes = BTreeSet::new();
        for row in &self.library {
            if !fishes.insert(row.fish_id) {
                return Err(Error::Mismatch);
            }
            rules.capacity(row.fish_id, row.star)?;
        }
        self.equipment.layout()?;
        Ok(())
    }
}
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct FishRule {
    pub id: u16,
    pub career_type: u8,
}
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct StarRule {
    pub capacity: u8,
}
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Rules {
    pub schema: u8,
    pub slots: BTreeMap<u8, u8>,
    pub fish: BTreeMap<u16, FishRule>,
    pub stars: BTreeMap<u16, BTreeMap<u8, StarRule>>,
}
impl Rules {
    pub(crate) fn bundled() -> Result<Self> {
        let value: Self =
            serde_json::from_str(include_str!("rules.json")).map_err(|_| Error::Rules)?;
        if value.schema != 1
            || value.slots
                != BTreeMap::from([
                    (1, 6),
                    (2, 6),
                    (3, 9),
                    (4, 10),
                    (5, 10),
                    (6, 12),
                    (7, 13),
                    (8, 13),
                ])
            || !value.fish.contains_key(&38)
            || value
                .fish
                .iter()
                .any(|(id, row)| *id != row.id || !value.stars.contains_key(id))
        {
            return Err(Error::Rules);
        }
        Ok(value)
    }
    pub(crate) fn capacity(&self, fish: u16, star: u8) -> Result<u8> {
        self.stars
            .get(&fish)
            .and_then(|v| v.get(&star))
            .map(|v| v.capacity)
            .ok_or(Error::Rules)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Selection {
    pub partner: u32,
    pub combination: Vec<[u32; 2]>,
    pub release: bool,
}
impl Selection {
    pub(crate) fn rows(partner: u32, rows: [[u32; 2]; 4], release: bool) -> Result<Self> {
        let value = Self {
            partner,
            combination: rows.into_iter().filter(|row| row[1] != 0).collect(),
            release,
        };
        value.validate()?;
        Ok(value)
    }
    pub(crate) fn validate(&self) -> Result<usize> {
        if self.partner == 0 || !(1..=4).contains(&self.combination.len()) {
            return Err(Error::Selection);
        }
        let mut seen = BTreeSet::new();
        let mut total = 0usize;
        for [fish, count] in &self.combination {
            if *fish == 0
                || *fish > u32::from(u16::MAX)
                || !(1..=8).contains(count)
                || !seen.insert(*fish)
            {
                return Err(Error::Selection);
            }
            total += *count as usize;
        }
        if total > 8 {
            return Err(Error::Selection);
        }
        Ok(total)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Plan {
    pub selection: Selection,
    pub identity: Identity,
    pub before: String,
    pub library: Vec<LibraryRow>,
    pub partner_star: u8,
    pub displaced: Vec<[u32; 2]>,
    pub temporary: Vec<[u32; 2]>,
    pub operations: Vec<Operation>,
    pub after: String,
    pub layout: Vec<[u32; 2]>,
}
pub(crate) fn plan(snapshot: &Snapshot, selection: &Selection, rules: &Rules) -> Result<Plan> {
    snapshot.validate(rules)?;
    let total = selection.validate()?;
    let pid = selection.partner;
    let partner = snapshot
        .partners
        .iter()
        .find(|row| row.partner_id == pid)
        .ok_or(Error::Selection)?;
    let library: BTreeMap<_, _> = snapshot
        .library
        .iter()
        .map(|row| (u32::from(row.fish_id), row))
        .collect();
    for [fish, _] in &selection.combination {
        if !library.contains_key(fish) || !rules.fish.contains_key(&(*fish as u16)) {
            return Err(Error::Selection);
        }
    }
    let slots: Vec<u8> = rules
        .slots
        .iter()
        .filter(|(_, star)| **star <= partner.star)
        .map(|(slot, _)| *slot)
        .collect();
    if slots.len() < 4.max(total) {
        return Err(Error::Selection);
    }
    let before = snapshot.equipment.layout()?;
    let empty = Parts::default();
    let own = before.get(&pid).unwrap_or(&empty);
    let own_order: Vec<u32> = snapshot
        .equipment
        .list
        .iter()
        .find(|row| row.partner_id == pid)
        .into_iter()
        .flat_map(|row| {
            row.fishing_list
                .iter()
                .filter(|slot| slot.fish_id != 0)
                .map(|slot| slot.fish_id)
        })
        .collect();
    if !own.extension.is_empty() || own.ordinary.keys().any(|slot| *slot > 8) {
        return Err(Error::ProtectedSlots);
    }
    let mut used: BTreeMap<u32, Vec<(u32, u8, bool)>> = BTreeMap::new();
    for (hero, parts) in &before {
        for (slot, fish) in &parts.ordinary {
            used.entry(*fish).or_default().push((*hero, *slot, false));
        }
        for (slot, fish) in &parts.extension {
            used.entry(*fish).or_default().push((*hero, *slot, true));
        }
    }
    let power = |hero: u32| {
        snapshot
            .partners
            .iter()
            .find(|row| row.partner_id == hero)
            .map_or(0, |row| row.power)
    };
    let mut displaced = Vec::new();
    let mut temporary = Vec::new();
    let mut returns = Vec::new();
    for [fish, count] in &selection.combination {
        let cap = rules.capacity(*fish as u16, library[fish].star)? as usize;
        let others: Vec<_> = used
            .get(fish)
            .into_iter()
            .flatten()
            .filter(|row| row.0 != pid)
            .copied()
            .collect();
        let heroes: BTreeSet<_> = others.iter().map(|row| row.0).collect();
        let reserve = if *count > 1 { 2 } else { 1 };
        if cap != 0 && cap < reserve {
            return Err(Error::Capacity);
        }
        let required = if cap == 0 {
            0
        } else {
            (heroes.len() + reserve).saturating_sub(cap)
        };
        if required > 0 && !selection.release {
            return Err(Error::Capacity);
        }
        let mut removable: Vec<_> = heroes
            .iter()
            .filter(|hero| {
                others
                    .iter()
                    .filter(|row| row.0 == **hero)
                    .all(|row| !row.2 && row.1 <= 8)
            })
            .copied()
            .collect();
        removable.sort_by_key(|hero| (power(*hero), *hero));
        if removable.len() < required {
            return Err(Error::Capacity);
        }
        let released: BTreeSet<_> = removable.into_iter().take(required).collect();
        let mut removed: Vec<_> = others
            .iter()
            .filter(|row| released.contains(&row.0))
            .copied()
            .collect();
        removed.sort_by_key(|row| (power(row.0), row.0, row.1));
        displaced.extend(removed.iter().map(|row| [row.0, u32::from(row.1)]));
        let permanent = if cap == 0 {
            0
        } else {
            (heroes.len() + 1).saturating_sub(cap)
        };
        if required > permanent {
            let hero = released
                .iter()
                .filter(|hero| others.iter().filter(|row| row.0 == **hero).count() == 1)
                .min_by_key(|hero| (power(**hero), **hero));
            if let Some(hero) = hero {
                for row in removed.iter().filter(|row| row.0 == *hero) {
                    temporary.push([row.0, u32::from(row.1)]);
                    returns.push([row.0, u32::from(row.1), *fish]);
                }
            }
        }
    }
    let targets: BTreeSet<_> = selection.combination.iter().map(|row| row[0]).collect();
    let available = |fish: u32| -> bool {
        if targets.contains(&fish) || !library.contains_key(&fish) {
            return false;
        }
        let Ok(cap) = rules.capacity(fish as u16, library[&fish].star) else {
            return false;
        };
        let others: BTreeSet<_> = used
            .get(&fish)
            .into_iter()
            .flatten()
            .filter(|row| row.0 != pid)
            .map(|row| row.0)
            .collect();
        cap == 0 || others.len() < cap as usize
    };
    let mut candidates = Vec::new();
    for fish in own_order.iter().copied().chain(library.keys().copied()) {
        if !candidates.contains(&fish) {
            candidates.push(fish);
        }
    }
    let fillers: Vec<_> = candidates
        .into_iter()
        .filter(|fish| {
            available(*fish)
                && rules
                    .fish
                    .get(&(*fish as u16))
                    .is_some_and(|row| row.career_type != 3)
        })
        .take(3)
        .collect();
    if fillers.len() != 3 {
        return Err(Error::Fillers);
    }
    let mut selected: Vec<_> = fillers
        .iter()
        .take(3.min(slots.len() - total))
        .copied()
        .collect();
    for [fish, count] in &selection.combination {
        selected.extend(std::iter::repeat(*fish).take(*count as usize));
    }
    for fish in &own_order {
        if selected.len() < slots.len() && available(*fish) && !selected.contains(fish) {
            selected.push(*fish);
        }
    }
    let mut operations: Vec<Operation> = displaced.iter().map(|row| [row[0], row[1], 0]).collect();
    operations.extend(own.ordinary.keys().map(|slot| [pid, u32::from(*slot), 0]));
    let prepared: Vec<_> = fillers
        .iter()
        .copied()
        .chain(selected.iter().skip(3).copied())
        .collect();
    operations.extend(
        slots
            .iter()
            .zip(&prepared)
            .map(|(slot, fish)| [pid, u32::from(*slot), *fish]),
    );
    operations.extend(
        slots
            .iter()
            .zip(prepared.iter().zip(&selected))
            .filter(|(_, (old, new))| old != new)
            .map(|(slot, (_, fish))| [pid, u32::from(*slot), *fish]),
    );
    operations.extend(returns);
    let mut after = before.clone();
    for op in &operations {
        after = changed(&after, *op)?;
    }
    Ok(Plan {
        selection: selection.clone(),
        identity: snapshot.identity.clone(),
        before: canonical(&before),
        library: snapshot.library.clone(),
        partner_star: partner.star,
        displaced,
        temporary,
        operations,
        after: canonical(&after),
        layout: slots
            .iter()
            .zip(selected)
            .map(|(slot, fish)| [u32::from(*slot), fish])
            .collect(),
    })
}
