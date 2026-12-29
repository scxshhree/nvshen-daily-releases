//! Native-known progress remains an unresolved row in the ORIGINAL dispatch table.
use super::*;
use crate::dispatch_execute::receipt_binding::costs::StoredCosts;
use crate::dispatch_execute::receipt_binding::progress::{AcceptedAck, IndependentList};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Progress {
    kind: String,
    ack: AcceptedAck,
    list: Option<IndependentList>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) costs: Option<Box<StoredCosts>>,
}
impl Progress {
    pub(super) fn has_independent_list(&self) -> bool { self.list.is_some() }
    pub(super) fn validate(&self, before: &Before) -> Result<(), String> {
        before.validate()?;
        if self.kind != "dispatch-native-known-progress-v1" {
            return Err("Stored native progress kind changed".into());
        }
        self.ack
            .validate(&before.native, &before.selection.settings)?;
        if let Some(list) = &self.list {
            if list.ack() != &self.ack {
                return Err(
                    "Stored independent list does not retain the original accepted ACK".into(),
                );
            }
            list.validate(&before.native, &before.selection.settings)?;
        }
        if let Some(costs) = &self.costs {
            if self.list.as_ref() != Some(costs.list()) {
                return Err("Stored costs lost their original independent-list progress".into());
            }
            costs.validate(&before.native, &before.selection.settings)?;
        }
        Ok(())
    }
    pub(super) fn raw(&self, before: &Before) -> Result<String, String> {
        self.validate(before)?;
        let raw = serde_json::to_string(self).map_err(|_| error())?;
        if raw.len() > LIMIT {
            return Err("Stored dispatch progress exceeds its bound".into());
        }
        Ok(raw)
    }
    pub(super) fn parse(raw: &str, before: &Before) -> Result<Self, String> {
        if raw.len() > LIMIT {
            return Err("Stored native dispatch progress is oversized".into());
        }
        let value: Self = serde_json::from_str(raw).map_err(|_| error())?;
        if value.raw(before)? != raw {
            return Err("Stored native dispatch progress is noncanonical".into());
        }
        Ok(value)
    }
}

impl MutationPermit {
    pub(crate) fn require_finish_money(&self, money: Option<&PaidDispatch>) -> Result<(), String> {
        match (self.execution.original.selection.draft().kind(), money) {
            (ActionKind::DiamondRefresh30, Some(money)) => money.require_permit(self),
            (ActionKind::DiamondRefresh30, None) | (_, Some(_)) => {
                Err("Dispatch finalization does not retain its exact paid/free owner".into())
            }
            (_, None) => Ok(()),
        }
    }
    fn save_progress(&mut self, next: Progress) -> Result<(), String> {
        if self.local != Local::Handed {
            return Err(
                "Native-known dispatch progress needs its original handed operation".into(),
            );
        }
        let before = &self.execution.original.before;
        let expected = self
            .progress
            .as_ref()
            .map(|progress| progress.raw(before))
            .transpose()?;
        let raw = next.raw(before)?;
        self.receipt.database(|db| {
            storage::checked_path(&self.receipt.journal.path, true)?;
            storage::schema(db, false)?;
            Journal::check(db, &self.receipt.identity, "dispatch")?;
            storage::role_fence(db, &self.receipt.role_key, Some(&self.receipt.id))?;
            storage::require_progress_row(db, &self.receipt, "attempted", expected.as_deref())?;
            if db
                .execute(
                    "UPDATE dispatch_claim_receipts_v1 SET after_json=?,updated=MAX(updated,?)
                 WHERE id=? AND state='attempted' AND after_json IS ?",
                    params![
                        raw,
                        chrono::Utc::now().timestamp(),
                        self.receipt.id,
                        expected
                    ],
                )
                .map_err(|_| error())?
                != 1
            {
                return Err("The original dispatch progress changed during persistence".into());
            }
            storage::require_progress_row(db, &self.receipt, "attempted", Some(&raw))?;
            storage::validate_role_rows(db, &self.receipt.role_key, Some(&self.receipt.id))
        })?;
        self.progress = Some(next);
        Ok(())
    }
    pub(crate) fn record_original_ack(
        &mut self,
        fact: crate::transport::dispatch_actor_read::OriginalActorAck,
    ) -> Result<(), String> {
        let (saved, draft, wire, cursor, ack) = fact.into_inputs();
        let original = &self.execution.original;
        if !original.selection.uses_saved(&saved)
            || !original.selection.draft().same(&draft)
            || !original.wire.receipt_same_lineage(&wire)
            || self.progress.is_some()
        {
            return Err("The accepted ACK is foreign or already recorded".into());
        }
        self.save_progress(Progress {
            kind: "dispatch-native-known-progress-v1".into(),
            ack: AcceptedAck::capture(&draft, cursor, &ack)?,
            list: None,
            costs: None,
        })
    }
    pub(crate) fn record_original_list(
        &mut self,
        after: &crate::transport::dispatch_actor_read::AfterRead,
    ) -> Result<(), String> {
        let original = &self.execution.original;
        let (transition, history, time) =
            after.receipt_fact(&original.selection, &original.wire)?;
        // Preserve the known count in memory even if its durable save subsequently fails.
        self.knowledge.assignment_count = transition.assignment_count();
        self.knowledge.fact = Some(transition.proof().clone());
        let mut progress = self
            .progress
            .clone()
            .ok_or("Accepted ACK has not been persisted")?;
        if progress.list.is_some() {
            return Err("The independent native list was already recorded".into());
        }
        progress.list = Some(IndependentList::capture(transition, history, time)?);
        self.save_progress(progress)
    }
    pub(crate) fn record_original_costs(
        &mut self,
        fact: crate::transport::dispatch_actor_read::OriginalActorCosts,
    ) -> Result<(), String> {
        let (saved, draft, binding, input) = fact.into_inputs();
        let original = &self.execution.original;
        if !original.selection.uses_saved(&saved)
            || !original.selection.draft().same(&draft)
            || !original.wire.receipt_same_lineage(&binding)
        {
            return Err("Resource costs belong to another original dispatch receipt".into());
        }
        let costs = StoredCosts::capture(
            &original.before.native,
            &original.before.selection.settings,
            input,
        )?;
        let mut progress = self
            .progress
            .clone()
            .ok_or("Original ACK/list progress is missing")?;
        if progress.costs.is_some() || progress.list.as_ref() != Some(costs.list()) {
            return Err("The original resource cost save is repeated or has another list".into());
        }
        progress.costs = Some(Box::new(costs));
        self.save_progress(progress)
    }
    pub(crate) fn require_original_pair(
        &self,
        before: &crate::transport::dispatch_actor_read::BeforeRead,
        draft: &Draft,
        wire: &WireBinding,
    ) -> Result<(), String> {
        if self.local != Local::Handed
            || !self.execution.original.selection.uses_saved(before.saved())
            || !self.execution.original.selection.draft().same(draft)
            || !self.execution.original.wire.receipt_same_lineage(wire)
        {
            return Err("Original Actor finalization lost its handed receipt owners".into());
        }
        Ok(())
    }
}

pub(super) fn validate_pending(before_raw: &str, after: &str) -> Result<(), String> {
    if before_raw.len() > LIMIT {
        return Err("Original dispatch source is oversized".into());
    }
    let before: Before = serde_json::from_str(before_raw).map_err(|_| error())?;
    before.validate()?;
    Progress::parse(after, &before).map(|_| ())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::tests::{old_claim, state, Fixture};
    use super::*;
    use crate::dispatch_execute::tests::NOW;

    fn observed() -> (Fixture, MutationPermit, Progress) {
        let mut fixture = Fixture::new(ActionKind::Assignment);
        let mut permit = fixture.reserve();
        permit.prepare().unwrap();
        let _handoff = permit.handoff().unwrap();
        let transition = fixture.native.append_result(fixture.selection.draft());
        let list = IndependentList::capture(&transition, &fixture.native.cache, NOW).unwrap();
        let progress = Progress {
            kind: "dispatch-native-known-progress-v1".into(),
            ack: list.ack().clone(),
            list: Some(list),
            costs: None,
        };
        progress
            .validate(&permit.execution.original.before)
            .unwrap();
        (fixture, permit, progress)
    }

    #[test]
    fn dispatch_previous_day_acceptance_needs_original_ack_and_nonpaid_evidence() {
        for kind in [ActionKind::Assignment,ActionKind::TicketRefresh,ActionKind::DiamondRefresh30] {
            let mut fixture=Fixture::new(kind);
            let mut permit=fixture.reserve();
            permit.prepare().unwrap();
            let _handoff=permit.handoff().unwrap();
            let transition=fixture.native.append_result(fixture.selection.draft());
            let list=IndependentList::capture(&transition,&fixture.native.cache,NOW).unwrap();
            let mut progress=Progress{kind:"dispatch-native-known-progress-v1".into(),ack:list.ack().clone(),list:None,costs:None};
            let before=&permit.execution.original.before;
            let day=before.native.day();
            assert!(!refresh_recheck::past_nonpaid(before,&progress,day));
            assert_eq!(refresh_recheck::past_nonpaid(before,&progress,day+1),kind==ActionKind::TicketRefresh);
            if kind==ActionKind::DiamondRefresh30 {continue;}
            if kind==ActionKind::Assignment {progress.list=Some(list);}
            permit.save_progress(progress).unwrap();
            let role=fixture.native.context.role();
            let journal=fixture.journal();
            let source=&permit.execution.original.before.selection.source;
            assert!(journal.accepted_dispatch(&permit.receipt.identity,role,fixture.input.destination.path(),day+1).is_err());
            let get=|d|journal.accepted_dispatch(&permit.receipt.identity,role,source,d).unwrap();
            let past=get(day+1).unwrap();
            assert!(past.is_past_nonpaid(day+1));
            past.archive_past(day+1).unwrap();
            assert!(get(day+1).is_none());
            assert_eq!(state(&permit).0,"past_accepted");
            fixture.no_money_or_statistics();
        }
    }
    #[test]
    fn dispatch_progress_original_table_keeps_known_facts_pending_and_blocks_every_role_alias() {
        let (fixture, mut permit, progress) = observed();
        permit.save_progress(progress).unwrap();
        assert_eq!(state(&permit).0, "attempted");
        assert!(state(&permit).2.is_some());
        fixture
            .journal()
            .database(|db| {
                storage::role_fence(db, &permit.receipt.role_key, Some(&permit.receipt.id))
            })
            .unwrap();
        assert!(fixture
            .journal()
            .database(|db| storage::role_fence(db, &permit.receipt.role_key, None))
            .is_err());
        assert!(fixture
            .journal()
            .reserve_dispatch_mutation(fixture.execution_fixture())
            .is_err());
        assert!(permit.cancel_unhanded().is_err());
        fixture.no_money_or_statistics();
    }

    #[test]
    fn dispatch_progress_corrupt_native_history_or_extra_completion_fields_are_not_repaired() {
        for fault in [
            "ack",
            "history",
            "cursor",
            "unknown",
            "day",
            "mismatched-ack",
        ] {
            let (fixture, mut permit, progress) = observed();
            permit.save_progress(progress).unwrap();
            let raw = state(&permit).2.unwrap();
            let mut value: Value = serde_json::from_str(&raw).unwrap();
            match fault {
                "ack" => value["ack"]["packet"]["sequence"] = json!(0),
                "history" => {
                    value["list"]["history"].as_array_mut().unwrap().remove(1);
                }
                "cursor" => value["list"]["after_cursor"] = json!(1),
                "unknown" => value["receiptConfirmed"] = json!(true),
                "day" => value["list"]["native_time"] = json!(NOW + 86400),
                _ => value["list"]["ack"]["wire_cursor"] = json!(5),
            }
            let changed = match serde_json::from_value::<Progress>(value.clone()) {
                Ok(typed) => serde_json::to_string(&typed).unwrap(),
                Err(_) => serde_json::to_string(&value).unwrap(),
            };
            storage::fixture_connection(fixture.selection.journal_path())
                .execute(
                    "UPDATE dispatch_claim_receipts_v1 SET after_json=? WHERE id=?",
                    params![changed, permit.receipt.id],
                )
                .unwrap();
            assert!(
                fixture
                    .journal()
                    .database(|db| storage::role_fence(
                        db,
                        &permit.receipt.role_key,
                        Some(&permit.receipt.id)
                    ))
                    .is_err(),
                "{fault}"
            );
            assert_eq!(state(&permit).2.as_deref(), Some(changed.as_str()));
        }
    }

    #[test]
    fn dispatch_progress_compare_and_set_refuses_a_foreign_late_row_update() {
        let (fixture, mut permit, progress) = observed();
        let mut ack_only = progress.clone();
        ack_only.list = None;
        permit.save_progress(ack_only.clone()).unwrap();
        let original = state(&permit).2.unwrap();
        let later = progress.raw(&permit.execution.original.before).unwrap();
        storage::fixture_connection(fixture.selection.journal_path())
            .execute(
                "UPDATE dispatch_claim_receipts_v1 SET after_json=? WHERE id=?",
                params![later, permit.receipt.id],
            )
            .unwrap();
        assert!(permit.save_progress(progress).is_err());
        assert_ne!(state(&permit).2.as_deref(), Some(original.as_str()));
        assert_eq!(state(&permit).2.as_deref(), Some(later.as_str()));
    }

    #[test]
    fn dispatch_progress_historical_native_values_remain_savable_after_original_source_changes() {
        let (fixture, mut permit, progress) = observed();
        let prerequisite = fixture.prerequisite();
        let mut ack_only = progress.clone();
        ack_only.list = None;
        permit.save_progress(ack_only).unwrap();
        let path = fixture.input.source.path().join("task_params.json");
        let mut raw = std::fs::read(&path).unwrap();
        raw.push(b' ');
        std::fs::write(path, raw).unwrap();
        assert!(fixture.selection.recheck().is_err());
        permit.save_progress(progress).unwrap();
        assert_eq!(state(&permit).0, "attempted");
        assert!(state(&permit).2.is_some());
        assert!(prerequisite.require_execution().is_err());
    }

    #[test]
    fn dispatch_progress_cannot_be_attached_to_the_original_legacy_claim_kind() {
        let (fixture, permit, progress) = observed();
        let raw = progress.raw(&permit.execution.original.before).unwrap();
        let another = tempfile::tempdir().unwrap();
        let journal = Journal::new(&another.path().join("free-rewards-v1.sqlite3"));
        let id = old_claim(
            &journal,
            &permit.receipt.role_key,
            &permit.receipt.identity,
            "attempted",
            permit.receipt.day,
        );
        storage::fixture_connection(&journal.path)
            .execute(
                "UPDATE dispatch_claim_receipts_v1 SET after_json=? WHERE id=?",
                params![raw, id],
            )
            .unwrap();
        assert!(journal
            .database(|db| storage::role_fence(db, &permit.receipt.role_key, Some(&id)))
            .is_err());
        fixture.no_money_or_statistics();
    }
}
