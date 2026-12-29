//! Child of the frozen planner: persisted semantic replay never grants live custody.
use super::*;
use serde::Deserialize;

pub(crate) fn replay_saved(settings: &Value, evidence: &Value) -> Result<Plan> {
    crate::settings::dispatch_plan::receipt_snapshot::validate_stored_capture(settings)?;
    let edited=crate::settings::dispatch_plan::receipt_snapshot::uses_saved_row(settings);
    let identity = evidence["identity"].as_str().ok_or("Stored role identity is missing")?;
    if identity.len() != 64
        || !identity.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err("Stored role identity is invalid".into());
    }
    let revision = settings["revision"].as_str().ok_or("Stored revision is missing")?;
    let archive = settings["archiveSha256"].as_str().ok_or("Stored archive hash is missing")?;
    let sources: BTreeMap<String, Option<String>> =
        serde_json::from_value(settings["sourceHashes"].clone())
            .map_err(|_| "Stored original source hashes changed")?;
    let provenance = Provenance::new(
        revision.to_owned(), archive.to_owned(), sources, RoleBinding { identity:identity.into() },
    )?;
    let entry = match evidence["entry"].as_str() {
        Some("Manual") => Entry::Manual,
        Some("Daily") => Entry::Daily,
        Some("ManualDaily") => Entry::ManualDaily,
        Some("Maintenance") => Entry::Maintenance,
        Some("CompleteDailyV8") => Entry::CompleteDailyV8,
        _ => return Err("Stored dispatch entry is invalid".into()),
    };
    let original = (!settings["originalRow"].is_null()).then_some(&settings["originalRow"]);
    let protected = (!settings["protectedRow"].is_null()).then_some(&settings["protectedRow"]);
    if settings["protectedRowIsImporterDefault"].as_bool()
        != Some(!edited && original.is_none() && protected.is_some())
    {
        return Err("Stored dispatch importer-default/source-absence distinction changed".into());
    }
    let care = &settings["careDocument"];
    let daily = (!evidence["daily"].is_null()).then_some(&evidence["daily"]);
    let mut plan = match entry {
        Entry::ManualDaily => {
            let refresh_diamonds = evidence["manualDailyRefreshDiamonds"].as_bool()
                .filter(|_| daily.is_none())
                .ok_or("Manual daily dispatch must retain its explicit refresh choice")?;
            Plan::capture_manual_daily(original, protected, care, provenance, refresh_diamonds, edited)?
        }
        Entry::CompleteDailyV8=>{
            if daily.is_some(){return Err("Complete DAILY maintenance cannot use old daily-counter evidence".into());}
            let profile:crate::daily_complete::profile::Profile=serde_json::from_value(
                evidence.get("completeDailyProfile").cloned().ok_or("Complete DAILY dispatch profile missing")?
            ).map_err(|_|"Invalid complete DAILY dispatch profile")?;
            Plan::capture_complete_daily_v8(original,protected,care,provenance,&profile,edited)?
        },
        Entry::Maintenance if daily.is_none() && edited =>
            Plan::capture_saved_caretaker(original,protected,care,provenance)?,
        Entry::Maintenance if daily.is_none() => {
            Plan::capture_caretaker(original, protected, care, provenance)?
        }
        Entry::Maintenance => return Err("Stored maintenance contains daily progress".into()),
        _ if edited => Plan::capture_saved_edit(original,protected,care,provenance,entry,daily)?,
        _ => Plan::capture_imported(original, protected, care, provenance, entry, daily)?,
    };
    if let Some(headroom) = evidence.get("actchainHangjiHeadroom") {
        let headroom = headroom.as_u64().and_then(|value| u32::try_from(value).ok())
            .ok_or("Stored actchain dispatch headroom is invalid")?;
        plan = plan.with_actchain_headroom(headroom)?;
    }
    if let Some(bound) = evidence.get("caretakerReservation") {
        let bound = serde_json::from_value(bound.clone())
            .map_err(|_| "Stored caretaker reservation is malformed")?;
        plan = plan.with_caretaker_reservation(bound)?;
    }
    if plan.evidence() != *evidence {
        return Err("Stored whole plan differs from the original planner replay".into());
    }
    Ok(plan)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredRemaining {
    binding: String,
    assignments: u32,
    refreshes: u32,
    gold: Option<u32>,
}

pub(crate) fn replay_remaining(plan: &Plan, evidence: &Value) -> Result<Remaining> {
    let stored: StoredRemaining = serde_json::from_value(evidence.clone())
        .map_err(|_| "Stored dispatch remaining bounds are malformed")?;
    let initial = plan.remaining();
    if stored.binding != initial.binding
        || stored.assignments > initial.assignments
        || stored.refreshes > initial.refreshes
    {
        return Err("Stored remaining bounds belong to another plan or increased".into());
    }
    let spent = match (initial.gold, stored.gold) {
        (None, None) => 0,
        (Some(initial), Some(current)) => initial.checked_sub(current)
            .ok_or("Stored remaining diamonds increased")?,
        _ => return Err("Stored remaining changed the original monetary bound kind".into()),
    };
    let replayed = initial.after_confirmed(
        initial.assignments - stored.assignments,
        initial.refreshes - stored.refreshes,
        spent,
    )?;
    if serde_json::to_value(&replayed).map_err(|_| "Stored remaining serialization failed")?
        != *evidence
    {
        return Err("Stored remaining fields changed".into());
    }
    Ok(replayed)
}
