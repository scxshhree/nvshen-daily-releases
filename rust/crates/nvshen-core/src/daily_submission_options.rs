use super::RewardOptions;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Options {
    original: Value,
    dry: bool,
    only_ready: bool,
    stop_at: u16,
}

impl Options {
    pub(crate) fn from_original(value: Option<&Value>) -> Result<Self, String> {
        let original = value.ok_or("The original dailytask settings row is missing")?;
        let row = original
            .as_object()
            .ok_or("The original dailytask settings must be an object")?;
        let boolean = |name: &str, default: bool| -> Result<bool, String> {
            row.get(name).map_or(Ok(default), |value| {
                value
                    .as_bool()
                    .ok_or_else(|| format!("The original dailytask {name} must be boolean"))
            })
        };
        let only_ready = boolean("only_ready", true)?;
        let dry = boolean("dry_run", false)?;
        let stop_at = row.get("stop_at").map_or(Ok(100), |value| {
            value
                .as_u64()
                .filter(|value| *value <= 999)
                .map(|value| value as u16)
                .ok_or("The original dailytask stop_at must be an integer from 0 to 999")
        })?;
        Ok(Self {
            original: original.clone(),
            dry,
            only_ready,
            stop_at,
        })
    }

    pub(crate) fn dry(&self) -> bool {
        self.dry
    }

    pub(crate) fn original(&self) -> &Value {
        &self.original
    }

    pub(crate) fn reward_options(&self) -> RewardOptions {
        RewardOptions {
            dry: self.dry,
            enabled: true,
            maximum: 50,
            claim_upto: 100,
            claim_chest: false,
        }
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({
            "alias":"dailytask", "canonicalTask":"mainquest",
            "originalOnlyReady":self.only_ready, "originalStopAt":self.stop_at,
            "legacyControlsAffectSubmission":false, "dryRun":self.dry,
            "maxClaim":50, "claimChest":false, "achievements":false,
        })
    }
}

#[cfg(test)]
#[path = "daily_submission_options_tests.rs"]
mod tests;
