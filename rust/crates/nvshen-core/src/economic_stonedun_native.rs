//! Factories accept only sealed original Actor witnesses, never caller evidence.
use super::*;
use crate::transport::stonedun_native_read::action::{
    ActionCheck, ActionOwner, NativeAck, NativeKnown, NativePublication,
    NativeResources, NativeUnsent, PublicationCheck,
};

fn native_error(error: impl std::fmt::Display) -> Error {
    #[cfg(test)]
    eprintln!("stonedun original native witness refused: {error}");
    #[cfg(not(test))]
    let _ = error;
    Error::Proof
}

pub(super) fn fact(packet: &Packet) -> Result<Value, Error> {
    if packet.sequence == 0 { return Err(Error::Proof); }
    let data = crate::economic_resources::complete_native_packet(
        Codec::bundled().map_err(|_| Error::Proof)?, packet,
    ).map_err(native_error)?;
    Ok(json!({
        "command":packet.command,"sequence":packet.sequence,
        "bodySha256":hash(&packet.body),"data":data
    }))
}

impl OriginalAttempt {
    fn original_for_checked_owner(&self, check: &ActionCheck<'_>) -> Result<(), Error> {
        if self.owner.native.as_ref().is_none_or(|native| !native.same(check.owner())) {
            return Err(Error::Proof);
        }
        self.original()
    }

    fn from_original_actor(check: &mut ActionCheck<'_>) -> Result<Self, Error> {
        check.recheck().map_err(native_error)?;
        let native = check.owner().clone();
        let source = native.source();
        let saved = source.admission();
        let sources = source.sources();
        let (saved_policy, policy_sha256) = if let Some(funding) = native.funding() {
            funding.check_result_custody().map_err(native_error)?;
            (
                serde_json::to_value(funding.policy()).map_err(|_| Error::Invalid)?,
                funding.policy_sha256().to_string(),
            )
        } else {
            (Value::Null, hash(b"null"))
        };
        let before = Before {
            schema:1, journal:native.journal_path(),
            origin:OriginalSource {
                account:saved.account().into(), channel:saved.channel().into(),
                rid:source.role().rid, server:source.role().server_id.clone(),
                name:source.role().name.clone(),
                accounts:Source {
                    path:sources.accounts().path().into(),
                    sha256:sources.accounts().sha256().into(),
                },
                settings:Source {
                    path:sources.settings().path().into(),
                    sha256:sources.settings().sha256().into(),
                },
                imported:sources.imported().map(|marker| Source {
                    path:marker.path().into(),
                    sha256:marker.sha256().into(),
                }),
                saved_options:source.options().saved_values(), saved_policy, policy_sha256,
            },
            run_owner:native.run_id(), attempt_owner:native.attempt_id(),
            day:native.day().map_err(native_error)?, native_timestamp:native.timestamp(),
            native_clock:fact(native.clock_packet())?,
            proposal:native.proposal().evidence(),
            request_body:Codec::bundled().map_err(|_| Error::Invalid)?.encode(
                native.proposal().command().id(), &native.proposal().request_values(),
            ).map_err(|_| Error::Invalid)?,
            wallet:fact(native.wallet_packet())?,
            validated_proposal:std::sync::OnceLock::new(),
        };
        before.validate()?;
        let owner = Arc::new(Owner {
            session:native.nonce(), attempt:before.attempt_owner, run:before.run_owner,
            before_sha256:before.digest()?, native:Some(native),
            #[cfg(test)]
            fixture:std::sync::Mutex::new(false),
        });
        let original = Self { before, owner };
        check.recheck().map_err(native_error)?;
        original.original_for_checked_owner(check)?;
        Ok(original)
    }
}

impl Journal {
    fn original_stonedun_final_database<T>(
        &self, operation: impl FnOnce(&Transaction<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Err(Error::Storage);
        }
        let mut db = Connection::open(&self.path).map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_| Error::Storage)?;
        db.pragma_update(None, "synchronous", "FULL").map_err(|_| Error::Storage)?;
        Journal::schema(&db)?;
        // In rollback-journal mode acquire readers' commit-conflicting locks
        // BEFORE the final original publication check. WAL has no such wait.
        let transaction = db.transaction_with_behavior(rusqlite::TransactionBehavior::Exclusive)
            .map_err(|_| Error::Storage)?;
        Journal::schema(&transaction)?;
        let output = operation(&transaction)?;
        transaction.commit().map_err(|_| Error::Storage)?;
        Ok(output)
    }

    pub(crate) fn reserve_original_stonedun(
        &self, check: &mut ActionCheck<'_>,
    ) -> Result<StonedunPermit, Error> {
        let original = OriginalAttempt::from_original_actor(check)?;
        original.original_for_checked_owner(check)?;
        if self.identity != original.before.origin.identity()?
            || self.path != original.before.journal
        { return Err(Error::Changed); }
        self.check_bound_role(original.before.origin.rid, &original.before.origin.server)?;
        let before_json = raw(&original.before)?;
        let id = original.before.attempt_owner.simple().to_string();
        let role_key = original.before.origin.role_key()?;
        let debit_id = original.before.debit_id()?;
        #[cfg(all(test, windows))]
        crate::transport::stonedun_native_read::action::tests::sql_boundary(&self.path, "reserve");
        self.database(|db| {
            // This is AFTER the actual BEGIN IMMEDIATE lock wait.
            check.recheck().map_err(native_error)?;
            original.original_for_checked_owner(check)?;
            if debit_id.is_none() && original.before.proposal["command"]==13032
                && check.owner().source().manual_sweep_day().map_err(|_|Error::Changed)?==Some(original.before.day)
            {
                let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
                super::super::recruit::check_role_reservation(db,&owner.for_free_sweep(original.before.day))?;
            } else {
                super::super::recruit::check_pending_in(db, self)?;
            }
            foreign_in(db, &self.identity)?;
            create(db)?;
            let existing = rows(db)?;
            if existing.iter().any(|row| row.role_key == role_key && row.pending()) {
                return Err(Error::Pending);
            }
            if existing.iter().any(|row| row.role_key == role_key && (
                row.before.day == original.before.day && row.before.kind().ok() == original.before.kind().ok()
                    && row.before.attempt().ok() == original.before.attempt().ok()
                    && !matches!(row.terminal, Some(Terminal::ActorBeforeWire { .. }))
                || row.before.run_owner == original.before.run_owner && row.known.as_ref().is_some_and(|known| {
                    row.ack.as_ref().and_then(|ack| known.outcome(&row.before, ack).ok())
                        .is_some_and(|outcome| StonedunTerminalKind::observed(outcome).must_stop_run())
                })
            )) { return Err(Error::Confirmed); }
            if let Some(debit_id) = &debit_id {
                let funding = check.owner().funding().ok_or(Error::Proof)?;
                let gate = crate::spending::Gate::new(
                    &self.path, &original.before.origin.account, &original.before.origin.channel,
                    original.before.origin.rid, &original.before.origin.server, funding.policy().clone(),
                ).map_err(|_| Error::Invalid)?;
                gate.reserve_original_stonedun_in(
                    db, &self.path, debit_id, &ReservationQuote { before:&original.before },
                ).map_err(|error| match error {
                    crate::spending::Error::Pending => {Error::Pending},
                    crate::spending::Error::Limit | crate::spending::Error::Reserve => Error::Invalid,
                    _ => Error::Storage,
                })?;
            }
            check.recheck().map_err(native_error)?;
            let now = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO stonedun_attempts_v1 VALUES (?,?,?,?,?,?,?,?,'reserved',
                NULL,NULL,NULL,NULL,NULL,?,0,?,?)",
                params![id,self.identity,role_key,original.before.day,original.before.kind()?,
                    original.before.attempt()?,original.before.run_owner.to_string(),before_json,
                    debit_id,now,now],
            ).map_err(|_| Error::Storage)?;
            scan_rows(db,true)?;
            check.recheck().map_err(native_error)?;
            original.original_for_checked_owner(check)?;
            Ok(())
        })?;
        Ok(StonedunPermit { journal:self.clone(), id, original, before_json, version:0 })
    }
}

enum SqlGuard<'a, 'b> {
    Before(&'a mut ActionCheck<'b>),
    Final(&'a NativePublication, &'a mut PublicationCheck<'b>),
    Unsent(&'a NativeUnsent),
}
impl SqlGuard<'_, '_> {
    #[cfg(all(test, windows))]
    fn phase(&self) -> &'static str {
        match self {
            Self::Before(_) => "handoff",
            Self::Final(_, _) => "final",
            Self::Unsent(_) => "unsent",
        }
    }
    fn recheck(&mut self) -> Result<(), Error> {
        match self {
            Self::Before(check) => check.recheck().map_err(native_error),
            Self::Final(publication, check) => check.recheck(publication).map_err(native_error),
            Self::Unsent(unsent) => unsent.check().map_err(native_error),
        }
    }
}

impl StonedunPermit {
    pub(crate) fn original_receipt_pending(&self) -> Result<bool, Error> {
        self.original.original()?;
        self.journal.checked_paths()?;
        let db = Connection::open_with_flags(
            &self.journal.path, OpenFlags::SQLITE_OPEN_READ_ONLY,
        ).map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_| Error::Storage)?;
        Journal::schema(&db)?;
        let row = rows(&db)?.into_iter().find(|row| row.id == self.id).ok_or(Error::Changed)?;
        if row.identity != self.journal.identity || row.before_json != self.before_json {
            return Err(Error::Changed);
        }
        Ok(row.pending())
    }

    fn native_owner(&self, native: &ActionOwner) -> Result<(), Error> {
        if self.original.owner.native.as_ref().is_none_or(|owner| !owner.same(native)) {
            return Err(Error::Proof);
        }
        native.check_original().map_err(native_error)?;
        self.original.original()
    }

    fn update_original(
        &mut self, mut guard: SqlGuard<'_, '_>,
        change: impl FnOnce(&mut Row, &Transaction<'_>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.original.original()?;
        guard.recheck()?;
        #[cfg(all(test, windows))]
        crate::transport::stonedun_native_read::action::tests::sql_boundary(
            &self.journal.path, guard.phase(),
        );
        let final_publication = matches!(&guard, SqlGuard::Final(_, _));
        let apply = |db: &Transaction<'_>| {
            guard.recheck()?;
            let mut row = self.row(db)?;
            change(&mut row, db)?;
            self.original.original()?;
            guard.recheck()?;
            let changed = db.execute(
                "UPDATE stonedun_attempts_v1 SET state=?,handoff_json=?,ack_json=?,known_json=?,
                cost_json=?,terminal_json=?,version=version+1,updated=MAX(updated,?)
                WHERE id=? AND identity=? AND before_json=? AND version=? AND terminal_json IS NULL",
                params![row.state,row.handoff.as_ref().map(raw).transpose()?,
                    row.ack.as_ref().map(raw).transpose()?,row.known.as_ref().map(raw).transpose()?,
                    row.cost.as_ref().map(raw).transpose()?,row.terminal.as_ref().map(raw).transpose()?,
                    chrono::Utc::now().timestamp(),self.id,self.journal.identity,self.before_json,self.version],
            ).map_err(|_| Error::Storage)?;
            if changed != 1 { return Err(Error::Changed); }
            scan_rows(db,true)?;
            guard.recheck()?;
            self.original.original()?;
            Ok(())
        };
        if final_publication {
            self.journal.original_stonedun_final_database(apply)?;
        } else {
            self.journal.database(apply)?;
        }
        self.version = self.version.checked_add(1).ok_or(Error::Changed)?;
        guard.recheck()
    }

    pub(crate) fn handoff_original(
        &mut self, check: &mut ActionCheck<'_>,
    ) -> Result<StonedunHandoff, Error> {
        self.native_owner(check.owner())?;
        check.recheck().map_err(native_error)?;
        let before_sha256 = self.original.before.digest()?;
        let handoff = Handoff {
            attempt_owner:self.original.before.attempt_owner, before_sha256,
        };
        self.update_original(SqlGuard::Before(check), |row, _| {
            if row.state != "reserved" { return Err(Error::Changed); }
            row.handoff = Some(handoff);
            row.state = "handed".into();
            Ok(())
        })?;
        Ok(StonedunHandoff {
            command:self.original.before.proposal()?.command().id(),
            body:self.original.before.request_body.clone(),
        })
    }

    pub(crate) fn record_original_ack(&mut self, native: &NativeAck) -> Result<(), Error> {
        self.native_owner(native.owner())?;
        self.record_ack(&ActorAck {
            owner:Arc::clone(&self.original.owner),
            ack:Ack { wire_cursor:native.wire_cursor(), packet:fact(native.packet())? },
        })
    }

    pub(crate) fn record_original_known(&mut self, native: &NativeKnown) -> Result<(), Error> {
        self.native_owner(native.owner())?;
        self.record_known(&ActorKnown {
            owner:Arc::clone(&self.original.owner),
            known:Known {
                after:fact(native.after())?,
                native_clock:fact(native.clock())?,
                battle:native.battle().map(fact).transpose()?,
            },
        })
    }

    pub(crate) fn record_original_resources(
        &mut self, native: &NativeResources,
    ) -> Result<(), Error> {
        self.native_owner(native.owner())?;
        self.record_resources(&ActorResources {
            owner:Arc::clone(&self.original.owner),
            resources:Resources {
                events:native.events().iter().map(fact).collect::<Result<Vec<_>,_>>()?,
                after_wallet:fact(native.wallet())?,
            },
        })
    }

    pub(crate) fn finish_original_known(
        &mut self, native: &NativePublication, check: &mut PublicationCheck<'_>,
    ) -> Result<StonedunTerminalKind, Error> {
        self.native_owner(native.owner())?;
        let mut outcome = None;
        self.update_original(SqlGuard::Final(native, check), |row, _| {
            if row.state != "known" { return Err(Error::Proof); }
            let known = row.known.as_ref().ok_or(Error::Proof)?;
            let cost = row.cost.as_ref().ok_or(Error::Proof)?;
            let ack = row.ack.as_ref().ok_or(Error::Proof)?;
            let final_resources = FinalResources {
                cost_sha256:hash(raw(cost)?.as_bytes()),
                known_sha256:hash(raw(known)?.as_bytes()),
                packets:native.packets().iter().map(fact).collect::<Result<Vec<_>,_>>()?,
                post_state_request_cursor:native.post_cursor(),
                wallet_request_cursor:native.wallet_cursor(),
                clock_request_cursor:native.clock_cursor(),
                wallet_clock:fact(native.wallet_clock())?,
                after_wallet:fact(native.after_wallet())?,
                native_clock:fact(native.final_clock())?,
            };
            final_resources.validate(&row.before, ack, known, cost)?;
            let kind = StonedunTerminalKind::observed(known.outcome(&row.before, ack)?);
            row.terminal = Some(Terminal::Complete {
                before_sha256:row.before.digest()?, outcome:kind, final_resources,
            });
            row.state = "complete".into();
            outcome = Some(kind);
            Ok(())
        })?;
        outcome.ok_or(Error::Proof)
    }

    pub(crate) fn finish_original_unsent(&mut self, native: &NativeUnsent) -> Result<(), Error> {
        self.native_owner(native.owner())?;
        native.check().map_err(native_error)?;
        self.update_original(SqlGuard::Unsent(native), |row, db| {
            if row.state != "handed" || row.handoff.is_none()
                || row.ack.is_some() || row.known.is_some() || row.cost.is_some()
            { return Err(Error::Proof); }
            if let Some(debit_id) = &row.debit_id {
                let changed = db.execute(
                    "UPDATE entries SET state='cancelled',updated=MAX(updated,?)
                    WHERE id=? AND identity=? AND day=? AND category='stargod' AND state='pending'
                    AND reserved=? AND spent IS NULL AND income=0",
                    params![chrono::Utc::now().timestamp(),debit_id,row.identity,row.before.day,row.before.amount()?],
                ).map_err(|_| Error::Storage)?;
                if changed != 1 { return Err(Error::Changed); }
            }
            row.terminal = Some(Terminal::ActorBeforeWire {
                before_sha256:row.before.digest()?, attempt_owner:row.before.attempt_owner,
            });
            row.state = "not_sent".into();
            Ok(())
        })
    }
}
