//! Role-scoped cross-journal exclusion. These objects grant no send authority.
use super::*;
use std::sync::Arc;
pub(crate) struct RewardFence {
    custody: crate::settings::daily_complete::FreeJournalCustody,
    aliases: crate::accounts::RewardRoleAliases,
}
impl RewardFence {
    pub(crate) fn capture(
        path: &Path,
        aliases: crate::accounts::RewardRoleAliases,
    ) -> Result<Self, String> {
        let value = Self {
            custody: crate::settings::daily_complete::FreeJournalCustody::capture(path)?,
            aliases,
        };
        value.current()?;
        Ok(value)
    }
    pub(crate) fn current(&self) -> Result<(), String> {
        self.custody.current()?;
        self.aliases.current()?;
        if self.custody.existed_originally() {
            let db = Connection::open_with_flags(
                self.custody.path(),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .map_err(|_| error())?;
            db.busy_timeout(Duration::from_secs(5))
                .map_err(|_| error())?;
            let (rid, server) = self.aliases.receipt_role()?;
            let old = Journal::new(self.custody.path());
            for identity in self.aliases.identities()? {
                if old.guildbox_whole_pending(identity, rid, server)? {
                    return Err("旧公會戰宝箱结果待核实，未重发或继续".into());
                }
            }
            let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='free_reward_receipts' COLLATE NOCASE)",[],|row|row.get(0)).map_err(|_|error())?;
            if !present {
                return self.custody.current();
            }
            Journal::validate_composite_schema(&db)?;
            // Original markerless ordinary rows keep their original task scope. A
            // genuine composite origin is checked by the canonical existing validator.
            let mut ids = self.aliases.identities()?.clone();
            let (rid, server) = self.aliases.receipt_role()?;
            ids.insert(crate::legacy_giftcode::role_digest(rid, server)?);
            for identity in ids {
                for task in ["guildrace", "guildwar"] {
                    Journal::check_for_sender(&db, &identity, task, None, None)?;
                }
            }
        }
        self.aliases.current()?;
        self.custody.current()
    }
    pub(crate) fn lease(self: &Arc<Self>, economic: &Path) -> Result<RewardLease, String> {
        self.current()?;
        let origin =
            crate::settings::GuildsecretCrossOrigin::capture(economic, self.custody.path())?;
        let pair = origin.lock()?;
        // Mutation-only create_new custody gives the cross-producer SQL lease a
        // physical leaf even when no ordinary reward has run yet. This creates no
        // receipt row, schema, completion or replay authority; preview never calls it.
        self.custody.ensure_present()?;
        self.current()?;
        pair.adopt_receipts_after_original_create(|| self.custody.current())?;
        let db = if self.custody.existed_originally() {
            let db = Connection::open_with_flags(
                self.custody.path(),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
            )
            .map_err(|_| error())?;
            db.busy_timeout(Duration::from_secs(5))
                .map_err(|_| error())?;
            db.execute_batch("BEGIN IMMEDIATE").map_err(|_| error())?;
            Some(db)
        } else {
            None
        };
        let value = RewardLease {
            fence: self.clone(),
            db,
            pair,
        };
        value.current()?;
        Ok(value)
    }
}
pub(crate) struct RewardLease {
    fence: Arc<RewardFence>,
    db: Option<Connection>,
    pair: crate::settings::GuildsecretCrossLock,
}
impl RewardLease {
    pub(crate) fn current(&self) -> Result<(), String> {
        self.pair.current()?;
        self.fence.custody.current()?;
        self.fence.aliases.current()?;
        if let Some(db) = &self.db {
            let (rid, server) = self.fence.aliases.receipt_role()?;
            let old = Journal::new(self.fence.custody.path());
            for identity in self.fence.aliases.identities()? {
                if old.guildbox_whole_pending(identity, rid, server)? {
                    return Err("旧公會戰宝箱结果待核实，未重发或继续".into());
                }
            }
            let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='free_reward_receipts' COLLATE NOCASE)",[],|row|row.get(0)).map_err(|_|error())?;
            if !present {
                self.fence.custody.current()?;
                return self.pair.current();
            }
            Journal::validate_composite_schema(db)?;
            let mut ids = self.fence.aliases.identities()?.clone();
            let (rid, server) = self.fence.aliases.receipt_role()?;
            ids.insert(crate::legacy_giftcode::role_digest(rid, server)?);
            for identity in ids {
                for task in ["guildrace", "guildwar"] {
                    Journal::check_for_sender(db, &identity, task, None, None)?;
                }
            }
        }
        self.fence.aliases.current()?;
        self.fence.custody.current()?;
        self.pair.current()
    }
}
impl Drop for RewardLease {
    fn drop(&mut self) {
        if let Some(db) = &self.db {
            let _ = db.execute_batch("ROLLBACK");
        }
    }
}
