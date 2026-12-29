use super::{
    domain::*,
    receipts::{Receipt, Status, Store},
    Error, Result,
};
use std::collections::{BTreeMap, BTreeSet};

// No JSON command/body method is exposed to the planner or caller.
#[allow(async_fn_in_trait)]
pub(crate) trait Native316 {
    fn current(&self) -> Result<()>;
    fn identity(&self) -> &Identity;
    async fn snapshot(&mut self) -> Result<Snapshot>;
    async fn equipment(&mut self) -> Result<Layout>;
    async fn detail(&mut self, partner: u32, expected: &Layout) -> Result<()>;
    async fn combat_idle(&mut self) -> Result<()>;
    async fn wear(&mut self, operation: Operation) -> Result<()>;
}
pub(crate) struct Runner<P> {
    pub port: P,
    pub store: Store,
    pub rules: Rules,
}
impl<P: Native316> Runner<P> {
    pub(crate) async fn preview(&mut self, selection: &Selection) -> Result<Plan> {
        self.port.current()?;
        let snapshot = self.port.snapshot().await?;
        if &snapshot.identity != self.port.identity() {
            return Err(Error::Custody);
        }
        plan(&snapshot, selection, &self.rules)
    }
    pub(crate) async fn execute(&mut self, selected: &Plan) -> Result<String> {
        self.port.current()?;
        self.store.current()?;
        if self.store.all()?.iter().any(|(_, row)| row.blocks()) {
            return Err(Error::Pending);
        }
        let snapshot = self.port.snapshot().await?;
        if &snapshot.identity != self.port.identity()
            || plan(&snapshot, &selected.selection, &self.rules)? != *selected
        {
            return Err(Error::Stale);
        }
        self.port.combat_idle().await?;
        let name = self.store.fresh_name()?;
        let mut receipt = Receipt::new(&snapshot, selected);
        self.store.save(&name, &receipt)?;
        let initial = snapshot.equipment.layout()?;
        self.apply(&name, &mut receipt, initial, &selected.operations, false)
            .await?;
        let final_layout = self.port.equipment().await?;
        if canonical(&final_layout) != selected.after {
            return Err(Error::Mismatch);
        }
        let touched: BTreeSet<_> = selected.operations.iter().map(|op| op[0]).collect();
        for hero in touched {
            self.port.detail(hero, &final_layout).await?;
        }
        self.port.current()?;
        receipt.status = Status::Applied;
        self.store.save(&name, &receipt)?;
        Ok(name)
    }
    async fn apply(
        &mut self,
        name: &str,
        receipt: &mut Receipt,
        mut expected: Layout,
        operations: &[Operation],
        restoring: bool,
    ) -> Result<()> {
        if self.port.equipment().await? != expected {
            return Err(Error::ManualDrift);
        }
        for operation in operations {
            self.port.current()?;
            self.store.current()?;
            let after = changed(&expected, *operation)?;
            receipt.attempted = receipt.attempted.checked_add(1).ok_or(Error::Receipt)?;
            receipt.states.push(canonical(&after));
            if restoring {
                receipt.restore_attempted += 1;
            }
            // Persist and fsync before any byte or signature can enter the socket actor.
            self.store.save(name, receipt)?;
            self.port.current()?;
            self.port.wear(*operation).await?;
            if self.port.equipment().await? != after {
                return Err(Error::Mismatch);
            }
            receipt.confirmed += 1;
            if restoring {
                receipt.restore_confirmed += 1;
            }
            self.store.save(name, receipt)?;
            expected = after;
        }
        Ok(())
    }
    pub(crate) async fn restore(&mut self, name: &str) -> Result<()> {
        self.port.current()?;
        self.store.current()?;
        let all = self.store.all()?;
        if all.iter().any(|(file, row)| file != name && row.blocks()) {
            return Err(Error::Pending);
        }
        let mut receipt = all
            .into_iter()
            .find(|(file, _)| file == name)
            .map(|(_, row)| row)
            .ok_or(Error::Receipt)?;
        if receipt.status == Status::Restored || &receipt.identity != self.port.identity() {
            return Err(Error::Receipt);
        }
        let current = self.port.equipment().await?;
        let text = canonical(&current);
        let allowed = if receipt.status == Status::Pending {
            receipt
                .states
                .get(receipt.confirmed..)
                .ok_or(Error::Receipt)?
        } else {
            &receipt.states
        };
        if !allowed.contains(&text) {
            if !interrupted_duplicate(&receipt, &current)? {
                return Err(Error::ManualDrift);
            }
            self.port.detail(receipt.partner, &current).await?;
            receipt.recovery_observation = Some("missing_attempted_duplicate_slots".into());
            // The original Python recovery stores the extra observed layout as well.
            receipt.states.push(text.clone());
        }
        self.port.combat_idle().await?;
        let before = receipt.before.layout()?;
        let operations = restore_operations(&receipt, &current, &before)?;
        receipt.status = Status::Restoring;
        receipt.restore_origin = Some(text);
        receipt.restore_operations = operations.clone();
        receipt.restore_attempted = 0;
        receipt.restore_confirmed = 0;
        self.store.save(name, &receipt)?;
        self.apply(name, &mut receipt, current, &operations, true)
            .await?;
        let final_layout = self.port.equipment().await?;
        if final_layout != before {
            return Err(Error::Mismatch);
        }
        let touched: BTreeSet<_> = receipt.operations.iter().map(|op| op[0]).collect();
        for hero in touched {
            self.port.detail(hero, &final_layout).await?;
        }
        self.port.current()?;
        receipt.status = Status::Restored;
        self.store.save(name, &receipt)?;
        Ok(())
    }
}
pub(crate) fn restore_operations(
    receipt: &Receipt,
    current: &Layout,
    before: &Layout,
) -> Result<Vec<Operation>> {
    let touched: BTreeSet<_> = receipt.operations.iter().map(|op| op[0]).collect();
    let empty = Parts::default();
    let mut repeated = BTreeSet::new();
    let mut counts = BTreeMap::new();
    for (hero, parts) in before {
        for fish in parts.ordinary.values() {
            *counts.entry((*hero, *fish)).or_insert(0usize) += 1;
        }
    }
    for ((hero, fish), count) in &counts {
        if touched.contains(hero) && *count > 1 {
            repeated.insert(*fish);
        }
    }
    let mut remove = Vec::new();
    let mut additions = Vec::new();
    for hero in &touched {
        let old = before.get(hero).unwrap_or(&empty);
        let now = current.get(hero).unwrap_or(&empty);
        if old.extension != now.extension
            || old
                .ordinary
                .keys()
                .chain(now.ordinary.keys())
                .any(|slot| *slot > 8)
        {
            return Err(Error::ProtectedSlots);
        }
        let slots: BTreeSet<_> = old
            .ordinary
            .keys()
            .chain(now.ordinary.keys())
            .copied()
            .collect();
        for slot in slots {
            let first = old.ordinary.get(&slot);
            let second = now.ordinary.get(&slot);
            if first != second
                || first.is_some_and(|f| repeated.contains(f))
                || second.is_some_and(|f| repeated.contains(f))
            {
                if second.is_some() {
                    remove.push([*hero, u32::from(slot), 0]);
                }
                if let Some(fish) = first {
                    additions.push([*hero, u32::from(slot), *fish]);
                }
            }
        }
    }
    additions.sort_by_key(|op| {
        (
            op[2],
            std::cmp::Reverse(counts.get(&(op[0], op[2])).copied().unwrap_or(0)),
            op[0],
            op[1],
        )
    });
    remove.extend(additions);
    Ok(remove)
}
pub(crate) fn interrupted_duplicate(receipt: &Receipt, current: &Layout) -> Result<bool> {
    if receipt.status != Status::Pending
        || receipt.attempted <= receipt.confirmed
        || receipt.attempted > receipt.operations.len()
        || receipt.attempted - receipt.confirmed > 3
        || receipt.states.len() != receipt.attempted + 1
    {
        return Ok(false);
    }
    let mut expected = receipt.before.layout()?;
    for (index, operation) in receipt
        .operations
        .iter()
        .take(receipt.attempted)
        .enumerate()
    {
        expected = changed(&expected, *operation)?;
        if canonical(&expected) != receipt.states[index + 1] {
            return Ok(false);
        }
    }
    let [pid, last, fish] = receipt.operations[receipt.attempted - 1];
    let combinations = receipt
        .combination
        .clone()
        .unwrap_or_else(|| vec![[receipt.target, receipt.copies]]);
    if pid != receipt.partner
        || fish == 0
        || !combinations.iter().any(|row| row[0] == fish && row[1] > 1)
    {
        return Ok(false);
    }
    if current
        .get(&pid)
        .and_then(|parts| parts.ordinary.get(&(last as u8)))
        != Some(&fish)
    {
        return Ok(false);
    }
    let slots: BTreeSet<_> = receipt
        .operations
        .iter()
        .take(receipt.attempted)
        .filter(|op| op[0] == pid && op[2] == fish)
        .map(|op| op[1] as u8)
        .collect();
    let empty = Parts::default();
    let actual = current.get(&pid).unwrap_or(&empty);
    let old = expected.get(&pid).unwrap_or(&empty);
    let missing: Vec<_> = slots
        .into_iter()
        .filter(|slot| old.ordinary.get(slot) == Some(&fish) && !actual.ordinary.contains_key(slot))
        .collect();
    if missing.is_empty() {
        return Ok(false);
    }
    for slot in missing {
        expected = changed(&expected, [pid, u32::from(slot), 0])?;
    }
    Ok(expected == *current)
}
