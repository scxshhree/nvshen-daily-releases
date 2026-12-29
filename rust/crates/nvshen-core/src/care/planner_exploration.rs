//! Exploration uses the original scheduler selection and per-role care profile.
use super::*;

impl Plan {
    pub(crate) fn exploration_kind(&self) -> Result<&str> {
        if !["interstellar", "labyrinth", "gem", "goldtouch"].contains(&self.kind.as_str()) || self.accounts.is_empty() {
            return Err(invalid());
        }
        Ok(&self.kind)
    }
    pub(in crate::care) fn exploration_identities(&self) -> Result<Vec<String>> {
        self.exploration_kind()?;
        Ok(self.accounts.iter().map(|row| row.identity.clone()).collect())
    }
    pub(crate) fn exploration_accounts(&self, accounts: &[Summary]) -> Result<()> {
        self.exploration_kind()?;
        if accounts.len() != self.accounts.len() { return Err(invalid()); }
        let mut seen = BTreeSet::new();
        for account in accounts {
            let selected = SelectedAccount::capture(account)?;
            let original = self.witness()?.accounts.iter().find(|row| row.id == account.id).ok_or_else(invalid)?;
            if !seen.insert(selected.identity.clone()) || !self.accounts.iter().any(|row|
                row.id == selected.id && row.identity == selected.identity)
                || serde_json::to_value(original).map_err(|_| invalid())? != serde_json::to_value(account).map_err(|_| invalid())? {
                return Err(invalid());
            }
        }
        Ok(())
    }
    pub(in crate::care) fn exploration_time(&self, now: i64) -> Result<()> {
        self.exploration_kind()?;
        if now < self.at || Moment::from_server(now)?.day != self.day { return Err(invalid()); }
        Ok(())
    }
    pub(in crate::care) fn exploration_profile(&self, identity: &str, profile: &Value) -> Result<()> {
        let kind = self.exploration_kind()?;
        if !self.exploration_identities()?.iter().any(|row| row == identity)
            || self.settings != care::for_identity(profile, identity)?
            || if kind=="gem"||kind=="goldtouch"{self.settings[kind]["enabled"]!=true}else{self.settings["exploration"]["enabled"]!=true||self.settings["exploration"][kind]!=true} { return Err(invalid()); }
        Ok(())
    }
    pub(crate) fn exploration_options(&self, identity: &str, original: &Value) -> Result<Value> {
        self.exploration_identities()?.iter().find(|row| row.as_str() == identity).ok_or_else(invalid)?;
        effective_options(self.exploration_kind()?, original, &self.settings)
    }
}

/// Deep-clone only the effective task options. Saved switches and unknown keys stay intact.
pub(crate) fn effective_options(kind: &str, original: &Value, profile: &Value) -> Result<Value> {
    let mut effective = original.as_object().cloned().ok_or_else(invalid)?;
    match kind {
        "goldtouch"=>{effective.insert("dry_run".into(),json!(false));effective.insert("do_base".into(),json!(true));},
        "gem" => return crate::gemrealm::effective(original,Some(&profile["gem"])),
        "interstellar" => {
            for (key, value) in [("do_fight", json!(true)), ("skip_fight", json!(true)),
                ("next_floor", json!(true)), ("max_rounds", json!(240)), ("floors", json!(3)), ("dry_run", json!(false))] {
                effective.insert(key.into(), value);
            }
        }
        "labyrinth" => {
            let rooms = profile["exploration"]["max_rooms"].as_u64().filter(|rooms| (1..=5000).contains(rooms)).ok_or_else(invalid)?;
            effective.insert("advance".into(), json!(true));
            effective.insert("max_rooms".into(), json!(rooms));
            effective.insert("dry_run".into(), json!(false));
        }
        _ => return Err(invalid()),
    }
    Ok(Value::Object(effective))
}

#[cfg(test)]
#[path = "planner_exploration_tests.rs"]
mod tests;
