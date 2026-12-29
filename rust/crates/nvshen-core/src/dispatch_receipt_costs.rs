//! Durable cost replay is structural validation, never native Actor authority.
use super::progress::IndependentList;
use super::*;
use crate::dispatch_execute::bag::{ticket_quantity, DeltaChain, Page, PageCollection};
use std::collections::VecDeque;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct CostTotals {
    pub(crate) intelligence: u32,
    pub(crate) diamonds: u32,
    pub(crate) tickets: u32,
    pub(crate) changed_ticket: Option<u32>,
}

/// Values can be replayed, but only the transport owner can submit them as original facts.
pub(crate) struct CostInputs {
    pub(crate) list: IndependentList,
    pub(crate) history: VecDeque<Packet>,
    pub(crate) before_bag_request: u64,
    pub(crate) before_bag_end: u64,
    pub(crate) bag_request: u64,
    pub(crate) bag_end: u64,
    pub(crate) full_assets: u64,
    pub(crate) native_time: i64,
    pub(crate) totals: CostTotals,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredCosts {
    kind: String,
    list: IndependentList,
    history: Vec<StoredFrame>,
    before_bag_request: u64,
    before_bag_end: u64,
    bag_request: u64,
    bag_end: u64,
    full_assets: u64,
    native_time: i64,
    totals: CostTotals,
}

impl StoredCosts {
    pub(crate) fn capture(
        original: &StoredDraft,
        settings: &Value,
        input: CostInputs,
    ) -> Result<Self> {
        let stored = Self {
            kind: "dispatch-action-costs-v1".into(),
            list: input.list,
            history: input.history.iter().map(StoredFrame::capture).collect(),
            before_bag_request: input.before_bag_request,
            before_bag_end: input.before_bag_end,
            bag_request: input.bag_request,
            bag_end: input.bag_end,
            full_assets: input.full_assets,
            native_time: input.native_time,
            totals: input.totals,
        };
        stored.validate(original, settings)?;
        Ok(stored)
    }
    pub(crate) fn list(&self) -> &IndependentList {
        &self.list
    }
    pub(crate) fn totals(&self) -> &CostTotals {
        &self.totals
    }

    pub(crate) fn validate(&self, original: &StoredDraft, settings: &Value) -> Result<()> {
        let transition = self.list.replay(original, settings)?;
        let draft = transition.draft();
        let codec = Codec::bundled().map_err(|error| error.to_string())?;
        let history = self
            .history
            .iter()
            .map(|frame| frame.packet(codec))
            .collect::<Result<VecDeque<_>>>()?;
        if self.kind != "dispatch-action-costs-v1"
            || history.is_empty()
            || history.len() > 128
            || self.native_time < self.list.native_time()
            || crate::spending::server_day(self.native_time).ok() != Some(original.day())
            || self.before_bag_request >= self.before_bag_end
            || self.before_bag_end >= draft.context().read_anchors()[0].sequence
            || self.bag_request < transition.after_cursor()
            || self.bag_request >= self.bag_end
            || self.bag_end >= self.full_assets
            || self.full_assets <= transition.after_cursor()
            || history
                .front()
                .is_none_or(|p| p.sequence > self.before_bag_request + 1)
            || history.back().is_none_or(|p| p.sequence < self.full_assets)
        {
            return Err("Stored action resource boundaries,day or native time changed".into());
        }
        for pair in history.iter().zip(history.iter().skip(1)) {
            if pair.0.sequence.checked_add(1) != Some(pair.1.sequence) {
                return Err("Stored resource history is incomplete or reordered".into());
            }
        }
        self.list.require_same_history(&history)?;
        let before = self.page(
            codec,
            &history,
            self.before_bag_request,
            self.before_bag_end,
        )?;
        let after = self.page(codec, &history, self.bag_request, self.bag_end)?;
        // This validates the exact touched instance chain, not the global completeness of either bag.
        let mut delta = DeltaChain::new(&before, draft.kind());
        for packet in history.iter().filter(|p| p.sequence > self.before_bag_end) {
            if packet.sequence <= transition.wire_cursor() {
                if matches!(packet.command, 10500..=10512) {
                    return Err(
                        "Inventory changed between the original bag and dispatch wire".into(),
                    );
                }
            } else if packet.sequence <= self.bag_request {
                match packet.command {
                    10510..=10512 => delta.apply(codec, packet).map_err(|e| e.to_string())?,
                    10500..=10509 => {
                        return Err("A foreign bag page entered the action delta window".into())
                    }
                    _ => {}
                }
            } else if matches!(packet.command, 10500 | 10504) {
                if packet.sequence > self.bag_end {
                    return Err(
                        "A late supplemental bag packet invalidated cost finalization".into(),
                    );
                }
            } else if matches!(packet.command, 10501..=10512) {
                return Err("Inventory changed during independent resource collection".into());
            }
        }
        let delta = delta.finish(&before, &after).map_err(|e| e.to_string())?;
        if ticket_quantity(&before).map_err(|e| e.to_string())?
            != u64::from(original.ticket_count_hint)
        {
            return Err("Observed original ticket quantity differs from the planner hint".into());
        }
        let (intelligence, diamonds) = self.currency_chain(codec, &transition, &history)?;
        let totals = CostTotals {
            intelligence,
            diamonds,
            tickets: delta.tickets_used(),
            changed_ticket: delta.changed_instance(),
        };
        if totals != self.totals
            || totals.intelligence != draft.intelligence_cost()
            || totals.diamonds != draft.configured_diamonds()
            || totals.tickets != u32::from(draft.kind() == ActionKind::TicketRefresh)
            || totals.changed_ticket.is_some() != (draft.kind() == ActionKind::TicketRefresh)
        {
            return Err("Stored action costs differ from the original native action".into());
        }
        Ok(())
    }

    fn page(
        &self,
        codec: &Codec,
        history: &VecDeque<Packet>,
        request: u64,
        end: u64,
    ) -> Result<Page> {
        let mut page = PageCollection::new();
        for packet in history
            .iter()
            .filter(|p| request < p.sequence && p.sequence <= end)
        {
            match packet.command {
                10500 | 10504 => page.push(codec, packet).map_err(|e| e.to_string())?,
                10501..=10512 => {
                    return Err("Stored bag read contains a conflicting inventory packet".into())
                }
                _ => {}
            }
        }
        page.finish().map_err(|e| e.to_string())
    }

    fn currency_chain(
        &self,
        codec: &Codec,
        transition: &ListTransition,
        history: &VecDeque<Packet>,
    ) -> Result<(u32, u32)> {
        let draft = transition.draft();
        let context = draft.context();
        let full = history
            .iter()
            .find(|p| p.sequence == self.full_assets)
            .ok_or("The independent full asset packet is missing")?;
        frame(codec, full, 10302)?;
        if history
            .iter()
            .any(|p| p.sequence > full.sequence && matches!(p.command, 10302 | 10305))
        {
            return Err("Assets changed after the independent full read".into());
        }
        for packet in history
            .iter()
            .filter(|p| p.sequence > transition.after_cursor())
        {
            match packet.command {
                23801..=23806 | 11001..=11099 | 16607 => {
                    return Err("Later native activity invalidated the action cost proof".into())
                }
                23800
                    if State::parse(frame(codec, packet, 23800)?)? != *transition.after_state() =>
                {
                    return Err("The dispatch list changed during cost finalization".into())
                }
                10301 | 11000 => {
                    let original = context
                        .read_anchors()
                        .into_iter()
                        .find(|p| p.command == packet.command)
                        .ok_or("A resource role or roster anchor is missing")?;
                    if frame(codec, packet, packet.command)?
                        != frame(codec, original, original.command)?
                    {
                        return Err("Native role or roster changed during cost finalization".into());
                    }
                }
                _ => {}
            }
        }
        let mut assets = context.assets().clone();
        let initial = assets
            .data
            .as_ref()
            .ok_or("Original cost asset baseline is missing")?;
        let initial_energy = integer(initial, "energy")?;
        let capacity = integer(initial, "energy_max")?;
        let initial_gold = integer(initial, "gold")?;
        let initial_red = integer(initial, "red_gold")?; let mut red = initial_red;
        let mut energy = initial_energy;
        let mut gold = initial_gold;
        let mut energy_changes = 0;
        let mut gross_debit = 0u32;
        for packet in history
            .iter()
            .filter(|p| transition.wire_cursor() < p.sequence && p.sequence <= full.sequence)
        {
            match packet.command {
                10302 => {
                    assets = Snapshot::full(packet.sequence, Some(frame(codec, packet, 10302)?))
                }
                10305 => assets.apply(packet.sequence, Some(&frame(codec, packet, 10305)?)),
                _ => continue,
            }
            let row = assets
                .data
                .as_ref()
                .ok_or("Action cost asset chain became invalid")?;
            let current_energy = integer(row, "energy")?;
            let current_gold = integer(row, "gold")?;
            let current_red = integer(row, "red_gold")?; if integer(row, "energy_max")? != capacity {
                return Err("Energy capacity or bound diamonds changed during the action".into());
            }
            if current_energy != energy {
                if energy_changes != 0
                    || draft.intelligence_cost() == 0
                    || energy.checked_sub(draft.intelligence_cost()) != Some(current_energy)
                {
                    return Err(
                        "Intelligence does not have one exact original action decrease".into(),
                    );
                }
                energy_changes += 1;
            }
            gross_debit = gross_debit
                .checked_add(
                    gold.checked_sub(current_gold).and_then(|g| red.checked_sub(current_red).and_then(|r| g.checked_add(r)))
                        .ok_or("Diamond income cannot offset the original action debit")?,
                )
                .ok_or("The gross diamond debit overflowed")?;
            energy = current_energy;
            gold = current_gold; red = current_red;
        }
        if initial_energy.checked_sub(draft.intelligence_cost()) != Some(energy)
            || energy_changes != u32::from(draft.intelligence_cost() > 0)
            || (u64::from(initial_gold) + u64::from(initial_red)).checked_sub(u64::from(draft.configured_diamonds())) != Some(u64::from(gold) + u64::from(red))
            || gross_debit != draft.configured_diamonds()
        {
            return Err(
                "The independent full assets did not confirm the original action costs".into(),
            );
        }
        Ok((draft.intelligence_cost(), gross_debit))
    }
}
