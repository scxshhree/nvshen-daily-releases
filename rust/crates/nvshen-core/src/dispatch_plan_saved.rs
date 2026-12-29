//! Store adapters retain source rows separately from derived caretaker invocations.
use super::*;

impl Plan {
    pub(crate) fn capture_manual_daily(
        original_row: Option<&Value>,
        protected_row: Option<&Value>,
        care_document: &Value,
        provenance: Provenance,
        refresh_diamonds: bool,
        edited: bool,
    ) -> Result<Self> {
        if original_row.is_some_and(|row| !row.is_object())
            || protected_row.is_some_and(|row| !row.is_object())
            || !edited && original_row.is_some() && original_row != protected_row
        {
            return Err("Manual daily dispatch source differs from its saved row".into());
        }
        bounded(original_row.unwrap_or(&Value::Null), 128_000)?;
        bounded(protected_row.unwrap_or(&Value::Null), 128_000)?;
        let saved = protected_row.map_or_else(|| json!({}), |row| json!({"dispatch": row}));
        let (_, derived) = crate::daily_complete::profile::simple_daily_profile(&saved, refresh_diamonds)?;
        let invocation = object(&derived["dispatch"], "Invalid manual daily dispatch recipe")?;
        let care = care_options(&invocation["options"])?;
        let diamond_refresh = boolean(invocation, "diamond_refresh", false)?;
        let gold = optional_number(invocation, "gold_budget", 0, 100_000)?;
        let assignments = if care.enabled { care.maximum } else { 0 };
        let refreshes = if care.enabled { care.refresh_maximum } else { 0 };

        // Old maintenance dispatch ignores the normal-mode row, using the
        // one-shot recipe for actions and the saved role policy for spending.
        let mut plan = Self::capture(None, care_document, provenance, Entry::Manual, None)?;
        let binding = digest(&serde_json::to_vec(&json!({
            "kind": "manual-daily-dispatch-plan",
            "base": plan.remaining.binding,
            "originalRow": original_row,
            "protectedRow": protected_row,
            "invocation": invocation,
            "refreshDiamonds": refresh_diamonds,
            "edited": edited,
        })).map_err(|_| "Manual daily dispatch binding could not be encoded")?);
        plan.entry = Entry::ManualDaily;
        plan.mode = Mode::Maintenance;
        plan.original_row = original_row.cloned();
        plan.options.unlimited = care.unlimited;
        plan.options.maximum = assignments;
        plan.options.auto_refresh = true;
        plan.options.refresh_maximum = refreshes;
        plan.options.stop_on_coin = !diamond_refresh;
        plan.care = care;
        plan.paid_refresh_allowed = diamond_refresh && plan.care.diamond_refresh;
        plan.remaining = Remaining { binding, assignments, refreshes, gold };
        plan.phases = Phases {
            prepare_idle: false,
            claim: assignments > 0,
            assign: assignments > 0,
            refresh: assignments > 0 && refreshes > 0,
            maintenance_idle: plan.care.idle_enabled,
        };
        plan.manual_daily_refresh = Some(refresh_diamonds);
        Ok(plan)
    }

    pub(crate) fn with_caretaker_reservation(
        mut self, evidence: crate::care::runtime_store::execution::Evidence,
    ) -> Result<Self> {
        if self.entry != Entry::Maintenance || self.mode != Mode::Maintenance
            || self.caretaker.is_some() { return Err("Invalid caretaker dispatch binding".into()); }
        let budget = evidence.budget(self.provenance.role.identity(), &self.provenance.revision,
            &self.resolved_profile)?;
        let budget = budget.map(|value| u32::try_from(value)
            .map_err(|_| "Caretaker dispatch budget is out of range")).transpose()?;
        self.remaining.gold = match (self.remaining.gold, budget) {
            (Some(old), Some(budget)) => Some(old.min(budget)),
            (Some(old), None) => Some(old),
            (None, budget) => budget,
        };
        self.remaining.binding = digest(&serde_json::to_vec(&json!({
            "kind":"caretaker-reserved-dispatch-v1","original":self.remaining.binding,
            "reservation":evidence,"gold":self.remaining.gold,
        })).map_err(|_| "Caretaker dispatch binding cannot be encoded")?);
        self.caretaker = Some(std::sync::Arc::new(evidence));
        Ok(self)
    }
    pub(crate) fn capture_saved_edit(
        original_row: Option<&Value>, protected_row: Option<&Value>, care_document: &Value,
        provenance: Provenance, entry: Entry, daily: Option<&Value>,
    ) -> Result<Self> {
        if original_row.is_some_and(|row| !row.is_object()) {
            return Err("Invalid original dispatch row".into());
        }
        Self::capture(protected_row,care_document,provenance,entry,daily)?
            .retain_source(original_row,protected_row,protected_row)
    }

    pub(crate) fn capture_saved_caretaker(
        original_row: Option<&Value>, protected_row: Option<&Value>, care_document: &Value,
        provenance: Provenance,
    ) -> Result<Self> {
        if protected_row.is_some_and(|row|row.get("maintenance").is_some()) {
            return Self::capture_saved_edit(original_row,protected_row,care_document,
                provenance,Entry::Maintenance,None);
        }
        let manual=Self::capture_saved_edit(original_row,protected_row,care_document,
            provenance.clone(),Entry::Manual,None)?;
        let care=manual.care();
        let invocation=json!({"maintenance":true,"options":manual.resolved_profile()["dispatch"],
            "gold_budget":if care.unlimited {Value::Null} else {json!(care.cycle_gold.min(care.day_gold))},
            "diamond_refresh":care.diamond_refresh});
        Self::capture(Some(&invocation),care_document,provenance,Entry::Maintenance,None)?
            .retain_source(original_row,protected_row,Some(&invocation))
    }

    pub(crate) fn capture_imported(
        original_row: Option<&Value>,
        protected_row: Option<&Value>,
        care_document: &Value,
        provenance: Provenance,
        entry: Entry,
        daily: Option<&Value>,
    ) -> Result<Self> {
        if original_row.is_some() && original_row != protected_row {
            return Err("Dispatch protected row differs from the original saved row".into());
        }
        if let Some(row) = original_row {
            object(row, "Invalid original dispatch row")?;
        }
        Self::capture(
            protected_row,
            care_document,
            provenance,
            entry,
            daily,
        )?
        .retain_source(original_row, protected_row, protected_row)
    }

    pub(crate) fn capture_caretaker(
        original_row: Option<&Value>,
        protected_row: Option<&Value>,
        care_document: &Value,
        provenance: Provenance,
    ) -> Result<Self> {
        if original_row.is_some_and(|row| row.get("maintenance").is_some()) {
            return Self::capture_imported(
                original_row,
                protected_row,
                care_document,
                provenance,
                Entry::Maintenance,
                None,
            );
        }
        let manual = Self::capture_imported(
            original_row,
            protected_row,
            care_document,
            provenance.clone(),
            Entry::Manual,
            None,
        )?;
        let dispatch = manual
            .resolved_profile()
            .get("dispatch")
            .ok_or("Missing complete role dispatch profile")?;
        let care = manual.care();
        let invocation = json!({
            "maintenance":true,
            "options":dispatch,
            "gold_budget":if care.unlimited {
                Value::Null
            } else {
                json!(care.cycle_gold.min(care.day_gold))
            },
            "diamond_refresh":care.diamond_refresh
        });
        Self::capture(
            Some(&invocation),
            care_document,
            provenance,
            Entry::Maintenance,
            None,
        )?
        .retain_source(original_row, protected_row, Some(&invocation))
    }

    fn retain_source(
        mut self,
        original_row: Option<&Value>,
        protected_row: Option<&Value>,
        invocation: Option<&Value>,
    ) -> Result<Self> {
        self.remaining.binding = digest(
            &serde_json::to_vec(&json!({
                "kind":"source-retained-imported-dispatch-plan",
                "capturedBinding":self.remaining.binding,
                "originalRow":original_row,
                "protectedRow":protected_row,
                "invocation":invocation
            }))
            .map_err(|_| "Imported dispatch binding could not be serialized")?,
        );
        self.original_row = original_row.cloned();
        Ok(self)
    }
}

#[cfg(test)]
#[path = "dispatch_plan_saved_tests.rs"]
mod tests;
