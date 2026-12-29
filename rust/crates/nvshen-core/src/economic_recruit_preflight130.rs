//! Child of economic::recruit; precise own-cleanup exception, never a broad bypass.
use super::*;
use crate::transport::recruit_native_read::cleanup::funding::CleanupBudgetQuote;

fn check_scope(db:&Connection,quote:&CleanupBudgetQuote<'_>)->Result<(),Error> {
    #[cfg(test)]
    let _deep_scope=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.scope");
    Journal::schema(db)?;
    let journal=Journal::for_role(quote.journal_path(),quote.identity(),quote.rid(),quote.server())?;
    let journal=journal.ticket_draw_scope(quote.free_daily_day().map_err(native_error)?);
    let owner=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    #[cfg(test)]
    let deep_arena_scope=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.arena-fence");
    super::super::arena235::check_role_pending(db,owner)?;
    #[cfg(test)]
    drop(deep_arena_scope);
    #[cfg(test)]
    let deep_own_scan=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.own-scope-scan");
    for row in scoped_rows(db,Some(owner))? {
        if !row.pending() || !owner.includes(&row.before.identity()?,&row.before.role_key()?) {continue;}
        #[cfg(test)]
        let deep_own_match=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.own-pending-match");
        let own=row.before.family=="cleanup" && row.before.attempt==quote.attempt() && row.before.run==quote.run()
            && row.before.identity()?==quote.identity() && row.before.rid==quote.rid() && row.before.server==quote.server()
            && row.before.journal==quote.journal_path() && row.before.amount==0 && row.debit_id.is_none()
            && quote.prepared_hash()==Some(digest(row.before_json.as_bytes()).as_str())
            && row.before.source==quote.source_evidence().map_err(native_error)?
            && digest(&row.before.body)==quote.current_request_hash().map_err(native_error)?;
        #[cfg(test)]
        drop(deep_own_match);
        if !own {return Err(Error::Pending);}
    }
    #[cfg(test)]
    drop(deep_own_scan);
    // Same original order as Gate: recruit -> native stonedun -> tower/old scopes.
    #[cfg(test)]
    let _deep_other_scopes=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.other-fences");
    super::super::stonedun::check_native_role_reservation(db,owner)?;
    super::super::tower::sweep::check_spending_reservation(db,quote.identity())?;
    Ok(())
}
pub(crate) fn check_read_in(db:&Connection,quote:&CleanupBudgetQuote<'_>)->Result<(),Error> {
    #[cfg(test)]
    let _deep_read_in=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.check-read-in");
    #[cfg(test)]
    let deep_validate_first=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.validate-first");
    quote.validate().map_err(native_error)?;
    #[cfg(test)]
    drop(deep_validate_first);
    #[cfg(test)]
    let deep_snapshot=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.snapshot-call");
    let checked=check_read_snapshot_in(db,quote);
    #[cfg(test)]
    drop(deep_snapshot);
    #[cfg(test)]
    let deep_validate_last=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.validate-last");
    quote.validate().map_err(native_error)?;
    #[cfg(test)]
    drop(deep_validate_last);
    checked
}
// Read-only snapshot validation returns no authority before the outer CURRENT endpoint.
fn check_read_snapshot_in(db:&Connection,quote:&CleanupBudgetQuote<'_>)->Result<(),Error> {
    #[cfg(test)]
    let _deep_snapshot_in=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.snapshot");
    check_scope(db,quote)?;
    if let Some(policy)=quote.retained_paid_policy().map_err(native_error)? {
        #[cfg(test)]
        let _deep_paid_route=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.paid-route");
        let gate=crate::spending::Gate::new(quote.journal_path(),quote.account(),quote.channel(),quote.rid(),quote.server(),
            policy.policy().clone()).map_err(|_|Error::Proof)?;
        gate.check_original_cleanup_financial_in(db,quote).map_err(|error| {
            match error {
                crate::spending::Error::Pending=>Error::Pending,
                crate::spending::Error::Limit|crate::spending::Error::Reserve=>Error::Invalid,
                _=>Error::Storage,
            }
        })?;
    } else {
        #[cfg(test)]
        let _deep_free_route=crate::transport::recruit_native_read::cleanup::cost_subspan("preflight.free-route");
        // Free/item/friendship cleanup retains the original cross-feature fence.
        validate_entries(db)?;
        if table_present(db,"entries")? {
            check_foreign_debits(db,quote.identity(),quote.free_daily_day().map_err(native_error)?)?;
        }
    }
    Ok(())
}
/// Persisted credit is attribution only; validate its unique original completed
/// cleanup and exact postread packets before any common scanner accepts the row.
pub(super) fn check_credit_links(rows:&[Row])->Result<(),Error> {
    let mut used=BTreeSet::new();
    for draw in rows.iter().filter(|row|row.before.family=="draw") {
        let Some(slot)=draw.before.proposal.get("slotAdmission").and_then(|slot|slot.get("ReleasedCleanupSlot")) else {continue;};
        let root=slot.as_object().filter(|root|root.len()==3).ok_or(Error::Storage)?;
        let attempt=root.get("cleanup_attempt").and_then(Value::as_str).ok_or(Error::Storage)?;
        let run=root.get("run").and_then(Value::as_str).ok_or(Error::Storage)?;
        if root.get("released_slots")!=Some(&json!(1)) || !uuid_valid(attempt) || !uuid_valid(run)
            || !used.insert(attempt.to_owned()) {return Err(Error::Storage);}
        let cleanup=rows.iter().find(|row|row.before.family=="cleanup"&&row.before.attempt==attempt).ok_or(Error::Storage)?;
        if cleanup.state!="complete" || cleanup.before.run!=run || draw.before.run!=run
            || cleanup.before.account!=draw.before.account || cleanup.before.channel!=draw.before.channel
            || cleanup.before.rid!=draw.before.rid || cleanup.before.server!=draw.before.server
            || cleanup.before.day!=draw.before.day || cleanup.before.journal!=draw.before.journal
            || cleanup.before.source!=draw.before.source["selection"]
            || cleanup.before.original_before["fundingPolicy"]!=draw.before.source["policy"] {return Err(Error::Storage);}
        let completed=cleanup.terminal.as_ref().ok_or(Error::Storage)?;
        let after=&completed.facts["after"];
        let intent=&cleanup.before.original_before["pendingIntent"];
        let proposal=&draw.before.proposal;
        let original=&draw.before.original_before;
        if intent["configuredCursor"]!=proposal["configuredCursor"] || intent["settledBefore"]!=proposal["settledBefore"]
            || intent["pool"]!=proposal["request"]["group_id"] || intent["consumption"]!=proposal["consumption"]
            || intent["options"]!=proposal["originalOptions"] || after["cursor"]!=original["cursor"]
            || after["wallet"]!=original["wallet"] || after["walletBase"]!=original["walletBase"]
            || after["walletUpdates"]!=original["walletUpdates"] || after["bag"]!=original["bag"]
            || proposal["slotAdmission"]!=original["slotAdmission"] {return Err(Error::Storage);}
        let frames=after["frames"].as_array().ok_or(Error::Storage)?;
        let commands=|command:u16|frames.iter().filter(|packet|packet["command"]==command).cloned().collect::<Vec<_>>();
        let field=|command:u16|commands(command).into_iter().last().ok_or(Error::Storage);
        let passes=after["passes"].as_array().filter(|rows|rows.len()==2).ok_or(Error::Storage)?;
        let windows=passes[1]["windows"].as_array().ok_or(Error::Storage)?;
        let owned=windows.iter().find(|window|window["domain"]==1).ok_or(Error::Storage)?;
        let packets=owned["packets"].as_array().ok_or(Error::Storage)?;
        if original["pool"]!=field(23200)? || original["role"]!=field(10301)? || original["clock"]!=field(1199)?
            || original["base"]!=json!(packets.iter().filter(|packet|packet["command"]==11025).collect::<Vec<_>>())
            || original["detail"]!=json!(packets.iter().filter(|packet|packet["command"]==11026).collect::<Vec<_>>())
            || original["detailRequests"]!=passes[1]["details"]
            || original["poolUpdates"]!=json!(frames.iter().filter(|packet|
                matches!(packet["command"].as_u64(),Some(23202|23204))).cloned().collect::<Vec<_>>()) {
            return Err(Error::Storage);
        }
        let after_clock=field(1199)?;
        if draw.before.clock.sequence!=after_clock["sequence"].as_u64().ok_or(Error::Storage)?
            || draw.before.clock.body!=serde_json::from_value::<Vec<u8>>(after_clock["body"].clone()).map_err(|_|Error::Storage)?
            || draw.before.clock.data!=after_clock["data"] {return Err(Error::Storage);}
    }
    Ok(())
}
