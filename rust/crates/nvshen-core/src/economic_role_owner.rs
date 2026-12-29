//! Immutable exclusion scope captured from existing account/domain role context.
//! This is not a native Actor, send permit or deserializable receipt authority.
use super::{digest_valid, Error, Journal};
use std::path::Path;

#[derive(Clone, Debug)]
pub(crate) struct RoleOwner {
    identity: String,
    rid: u32,
    server: String,
    role_key: String,
    independent_sweep_day: Option<i64>,
    arena_independent_day: Option<i64>,
    exploration_day: Option<i64>,
}
impl RoleOwner {
    pub(super) fn with_exploration_review(&self,day:i64)->Self {
        Self {exploration_day:Some(day),..self.clone()}
    }
    pub(super) fn for_ticket_draw(&self,day:i64)->Self {
        Self {exploration_day:Some(day),..self.independent_of_arena_refresh(day)}
    }
    pub(super) fn exploration_review_day(&self)->Option<i64> {
        self.approved_sweep_day().or_else(||self.exploration_day.filter(|d|*d>0 && crate::spending::is_full_approval_active()))
    }
    pub(crate) fn capture(identity: &str, rid: u32, server: &str) -> Result<Self, Error> {
        if !digest_valid(identity) { return Err(Error::Invalid); }
        let role_key = crate::legacy_giftcode::role_digest(rid,server).map_err(|_|Error::Invalid)?;
        Ok(Self {identity:identity.into(),rid,server:server.into(),role_key,independent_sweep_day:None,arena_independent_day:None,exploration_day:None})
    }
    pub(super) fn for_free_sweep(&self, day:i64) -> Self {
        Self { independent_sweep_day:Some(day), ..self.clone() }
    }
    pub(super) fn approved_sweep_day(&self)->Option<i64> {
        self.independent_sweep_day.filter(|day| *day>0 && crate::spending::is_full_approval_active())
    }
    pub(super) fn same_day_free_sweep(&self, identity:&str, rid:u32, server:&str, day:i64)->bool {
        day>0 && self.independent_sweep_day==Some(day) && self.identity==identity && self.matches_role(rid,server)
    }
    pub(super) fn independent_of_arena_refresh(&self,day:i64)->Self {
        Self {arena_independent_day:Some(day),independent_sweep_day:None,..self.clone()}
    }
    pub(super) fn same_day_arena_independent(&self,identity:&str,rid:u32,server:&str,day:i64)->bool {
        day>0 && self.arena_independent_day==Some(day) && self.identity==identity && self.matches_role(rid,server)
    }
    pub(super) fn prior_independent_attempt(&self, identity:&str, rid:u32, server:&str, day:i64) -> bool {
        self.identity == identity && self.matches_role(rid,server) && day>0
            && self.independent_sweep_day.is_some_and(|current|day<current)
    }
    pub(crate) fn identity(&self) -> &str { &self.identity }
    pub(crate) fn role_key(&self)->&str {&self.role_key}
    pub(super) fn actual_role274(&self) -> (u32, &str) { (self.rid, &self.server) }
    pub(crate) fn includes(&self, identity: &str, role_key: &str) -> bool {
        self.identity == identity || self.role_key == role_key
    }
    pub(crate) fn matches_role(&self, rid: u32, server: &str) -> bool {
        self.rid == rid && self.server == server
    }
}

impl Journal {
    /// The rid/server arguments come from the SAME retained real domain role.
    /// An arbitrary hash/report cannot supply or replace the native role key.
    pub(crate) fn for_role(
        path: &Path, identity: &str, rid: u32, server: &str,
    ) -> Result<Self, Error> {
        if path.file_name().and_then(|name|name.to_str()) != Some("diamond_spending.sqlite3") {
            return Err(Error::Invalid);
        }
        let role_owner = RoleOwner::capture(identity,rid,server)?;
        Ok(Self {path:path.into(),identity:identity.into(),role_owner:Some(role_owner)})
    }

    pub(crate) fn check_bound_role(&self, rid: u32, server: &str) -> Result<(), Error> {
        if let Some(owner) = &self.role_owner {
            if owner.identity() != self.identity || !owner.matches_role(rid,server) {
                return Err(Error::Changed);
            }
            return Ok(());
        }
        // The old identity-only constructor is retained solely for old fixtures.
        #[cfg(test)]
        { Ok(()) }
        #[cfg(not(test))]
        { Err(Error::Proof) }
    }
}

impl Journal {
    pub(crate) fn daily_arena_scope(mut self, day:i64)->Self {
        if day>0 && crate::spending::is_full_approval_active() {
            self.role_owner=self.role_owner.as_ref().map(|role| role.with_exploration_review(day));
        }
        self
    }
    pub(crate) fn daily_guild_scope(mut self, day: i64) -> Self {
        if crate::spending::is_full_approval_active() {
            self.role_owner = self.role_owner.as_ref().map(|role| role.independent_of_arena_refresh(day).with_exploration_review(day));
        }
        self
    }
}
