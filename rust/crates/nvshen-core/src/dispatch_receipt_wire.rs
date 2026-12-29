//! Child of original dispatch WireBinding; preserve its exact shared OnceLock lineage.
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredScope {
    rid: u32,
    server: String,
    name: String,
    started: i64,
    day: i64,
    role_sequence: u64,
    role_sha256: String,
    clock_sequence: u64,
    native_time: i64,
    activity_epoch: u64,
}
impl StoredScope {
    pub(crate) fn validate(&self, native: &Value, day: i64, time: i64) -> Result<(), String> {
        let role = &native["role"];
        if role["rid"].as_u64() != Some(u64::from(self.rid))
            || role["serverId"].as_str() != Some(self.server.as_str())
            || role["name"].as_str() != Some(self.name.as_str())
            || self.day != day || self.native_time < time || self.started > self.native_time
            || crate::spending::server_day(self.native_time).ok() != Some(day)
            || crate::spending::server_day(self.started).ok() != Some(day)
            || self.role_sequence == 0 || self.clock_sequence == 0
            || self.role_sha256.len() != 64
            || !self.role_sha256.bytes().all(|byte|byte.is_ascii_hexdigit())
        {
            return Err("Stored dispatch scope no longer describes the exact native role/day".into());
        }
        Ok(())
    }
    pub(crate) fn role_anchor(&self) -> (u64,String) {
        (self.role_sequence,self.role_sha256.clone())
    }
}

impl WireBinding {
    pub(crate) fn receipt_scope(&self, draft: &Draft) -> Result<StoredScope, String> {
        if !self.draft.same(draft) || self.guard.wire_assets.get().is_some()
            || (self.guard.checked.role_sequence,self.guard.checked.role_hash.clone())
                != draft.receipt_role_anchor()
        {
            return Err("Receipt binding is foreign or its original guard was already used".into());
        }
        let scope = &self.guard.scope;
        let checked = &self.guard.checked;
        let stored = StoredScope {
            rid:scope.rid,server:scope.server.clone(),name:scope.name.clone(),
            started:scope.started,day:scope.day,role_sequence:checked.role_sequence,
            role_sha256:checked.role_hash.clone(),clock_sequence:checked.clock_sequence,
            native_time:checked.time,activity_epoch:checked.epoch,
        };
        stored.validate(&draft.context().evidence(),draft.context().service_day(),
            draft.context().native_time())?;
        Ok(stored)
    }
    pub(crate) fn receipt_same_lineage(&self, other: &Self) -> bool {
        self.draft.same(&other.draft)
            && Arc::ptr_eq(&self.guard.wire_assets,&other.guard.wire_assets)
    }
}
