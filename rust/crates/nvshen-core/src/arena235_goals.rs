//! Immutable execution preferences; stored evidence creates no live admission.
use serde_json::{json, Value};

#[derive(Clone)]
pub(crate) struct ExecutionGoals235 {
    original: Value,
    effective: Value,
    daily: bool,
}

impl ExecutionGoals235 {
    pub(crate) fn manual(original: &Value) -> Self {
        Self { original: original.clone(), effective: original.clone(), daily: false }
    }

    pub(crate) fn daily(original: &Value) -> Result<Self, String> {
        crate::economic_callers::arena235::ArenaOptions315::parse(original)?;
        let mut effective = original.clone();
        let values = effective.as_object_mut().ok_or("Original DAILY arena options must be an object")?;
        // Exact original simple_daily_profile override; retain pick/is_auto,
        // dry_run, times and unknown original preferences without rewriting them.
        for (key, value) in [
            ("target_wins", json!(5)), ("max_fights", json!(10)),
            ("max_buy", json!(0)), ("daily_only", json!(false)),
            ("daily_five", json!(true)),
        ] { values.insert(key.into(), value); }
        crate::economic_callers::arena235::ArenaOptions315::parse(&effective)?;
        Ok(Self { original: original.clone(), effective, daily: true })
    }

    pub(crate) fn effective(&self) -> &Value { &self.effective }
    pub(crate) fn is_daily(&self) -> bool { self.daily }

    pub(crate) fn require_binding(&self, original: &Value, daily: bool) -> Result<(), String> {
        if &self.original != original || self.daily != daily {
            return Err("Original arena execution profile differs from its owner".into());
        }
        Ok(())
    }

    pub(crate) fn evidence(&self) -> Option<Value> {
        self.daily.then(|| json!({
            "schema":1, "kind":"simple_daily_arena_v1",
            "originalOptions":self.original, "effectiveOptions":self.effective,
            "grantsReplay":false,
        }))
    }

    pub(crate) fn replay(original: &Value, evidence: Option<&Value>) -> Result<Self, String> {
        let Some(evidence) = evidence else { return Ok(Self::manual(original)); };
        let derived = Self::daily(original)?;
        if derived.evidence().as_ref() != Some(evidence) {
            return Err("Stored arena execution profile is not the exact original DAILY derivation".into());
        }
        Ok(derived)
    }
}
