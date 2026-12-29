//! Child of original actual draw tests. Every row is produced by queued Actor.
use super::*;
use std::{cell::Cell, collections::BTreeMap};

thread_local! {
    static RESERVED:Cell<bool>=const {Cell::new(false)};
    static RAW_IMPORT:Cell<bool>=const {Cell::new(false)};
    static RESERVED_SEEN:Cell<u32>=const {Cell::new(0)};
    static ROLE_SETUP:Cell<u8>=const {Cell::new(0)};
}
struct Reset146;
impl Drop for Reset146 {fn drop(&mut self){RESERVED.with(|v|v.set(false));RAW_IMPORT.with(|v|v.set(false));ROLE_SETUP.with(|v|v.set(0));}}

pub(in crate::transport::recruit_native_read::action) fn fixture_before_import(source:&Path) {
    if RAW_IMPORT.with(Cell::get)||ROLE_SETUP.with(Cell::get)==2 {
        let mut care=explicit_care(440);
        if ROLE_SETUP.with(Cell::get)==2 {let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
            let mut row=explicit_care(0);row.as_object_mut().unwrap().remove("roles");care["roles"][identity]=row;}
        fs::write(source.join("unattended_settings.json"),serde_json::to_vec(&care).unwrap()).unwrap();
    }
}
pub(in crate::transport::recruit_native_read::action) fn fixture_after_care(store:&Store) {
    let mode=ROLE_SETUP.with(Cell::get);if mode==0{return;}
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let saved=store.snapshot().unwrap();store.save_care(saved.revision.as_deref(),Some(&identity),explicit_care(if mode==1{0}else{440})).unwrap();
    let saved=store.snapshot().unwrap();store.save_care(saved.revision.as_deref(),None,explicit_care(880)).unwrap();
}
pub(in crate::transport::recruit_native_read::action) fn skip_gui_default()->bool {RAW_IMPORT.with(Cell::get)}
pub(in crate::transport::recruit_native_read::action) fn set_raw_import(value:bool) {RAW_IMPORT.with(|raw|raw.set(value));}
pub(in crate::transport::recruit_native_read::action) fn reserved(path:&Path) {
    if RESERVED.with(|v|v.replace(false)) {
        audit(path,"recruit_draw_attempts_v1","reserved");
        RESERVED_SEEN.with(|v|v.set(v.get()+1));
    }
}

#[derive(Clone,Debug,PartialEq,Eq)]
struct Record146 {table:&'static str,id:String,state:String,before:String,phase:[Option<String>;5]}
fn records(path:&Path)->Vec<Record146> {
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let mut result=Vec::new();
    for table in ["recruit_draw_attempts_v1","recruit_cleanup_attempts_v1"] {
        let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",[table],|r|r.get(0)).unwrap();
        if !present {continue;}
        let mut statement=db.prepare(&format!("SELECT id,state,before_json,handoff_json,wire_json,ack_json,known_json,terminal_json FROM {table} ORDER BY id")).unwrap();
        let rows=statement.query_map([],|row|Ok(Record146 {table,id:row.get(0)?,state:row.get(1)?,before:row.get(2)?,
            phase:[row.get(3)?,row.get(4)?,row.get(5)?,row.get(6)?,row.get(7)?]})).unwrap()
            .collect::<std::result::Result<Vec<_>,_>>().unwrap();result.extend(rows);
    }
    result
}
fn save(path:&Path,rows:&[Record146]) {
    let mut db=Connection::open(path).unwrap();let tx=db.transaction().unwrap();
    for row in rows {tx.execute(&format!("UPDATE {} SET before_json=?,handoff_json=?,wire_json=?,ack_json=?,known_json=?,terminal_json=? WHERE id=?",row.table),
        rusqlite::params![row.before,row.phase[0],row.phase[1],row.phase[2],row.phase[3],row.phase[4],row.id]).unwrap();}
    tx.commit().unwrap();
}
fn original_policy(before:&Value)->&Value {
    if before["family"]=="cleanup" {&before["original_before"]["fundingPolicy"]}else{&before["policy"]}
}
fn selection(before:&Value)->&Value {if before["family"]=="cleanup" {&before["source"]}else{&before["source"]["selection"]}}
fn data_check(before:&Value,policy:&Value,selected:&Value)->std::result::Result<crate::spending::Policy,String> {
    crate::settings::recruit_policy::validate_historical_paid(policy,selected,
        before["account"].as_str().unwrap(),before["channel"].as_str().unwrap(),
        before["rid"].as_u64().unwrap() as u32,before["server"].as_str().unwrap())
}
fn lower_digest(value:&Value)->String {
    let policy:crate::spending::Policy=serde_json::from_value(value.clone()).unwrap();
    crate::settings::recruit_policy::digest_policy(&policy).unwrap()
}
fn variants(original:&Value)->Vec<(&'static str,Value)> {
    let mut cases=Vec::new();
    let mut change=|name,mutate:fn(&mut Value)| {let mut value=original.clone();mutate(&mut value);cases.push((name,value));};
    change("raw-empty",|p|p["rawSpending"]=json!({}));
    change("raw-null",|p|p["rawSpending"]=Value::Null);
    change("missing-day",|p|{p["rawSpending"].as_object_mut().unwrap().remove("day_limit");});
    change("missing-reserve",|p|{p["rawSpending"].as_object_mut().unwrap().remove("reserve");});
    change("missing-other",|p|{p["rawSpending"]["categories"].as_object_mut().unwrap().remove("other");});
    change("other-zero",|p|p["rawSpending"]["categories"]["other"]=json!(0));
    change("coherent-other-zero",|p|{p["rawSpending"]["categories"]["other"]=json!(0);
        p["effectivePolicy"]["categories"]["other"]=json!(0);p["policySha256"]=json!(lower_digest(&p["effectivePolicy"]));});
    change("foreign-role",|p|p["scope"]=json!({"role":crate::spending::identity("foreign146","gjx",7,"ns_300").unwrap()}));
    change("unknown-kind",|p|p["kind"]=json!("CallerPolicy"));
    change("settings-path",|p|p["settingsPath"]=json!(PathBuf::from(p["settingsPath"].as_str().unwrap()).with_file_name("foreign146.protected")));
    change("settings-revision",|p|p["settingsRevision"]=json!("d".repeat(64)));
    change("source-link",|p|p["importedSource"]=json!(PathBuf::from(p["settingsPath"].as_str().unwrap()).with_file_name("foreign146-source")));
    change("archive-link",|p|p["archiveSha256"]=json!("d".repeat(64)));
    change("care-link",|p|p["careSha256"]=json!("e".repeat(64)));
    change("unknown-field",|p|{p.as_object_mut().unwrap().insert("grantsAuthority".into(),json!(false));});
    change("reservation-authority",|p|p["grantsReservation"]=json!(true));
    change("draw-authority",|p|p["grantsDraw"]=json!(true));
    change("policy-digest",|p|p["policySha256"]=json!("f".repeat(64)));
    change("uppercase-digest",|p|p["policySha256"]=json!(p["policySha256"].as_str().unwrap().to_ascii_uppercase()));
    cases
}

fn resealed(original:&[Record146],policy:&Value,changed:&Value,links:&Value)->Vec<Record146> {
    let old=serde_json::to_string(policy).unwrap();let new=serde_json::to_string(changed).unwrap();
    let mut updated_links=links.clone();
    // Projection mutations keep all duplicate recorded selection copies in
    // agreement, so a raw->effective policy error is not only a stale mirror.
    for key in ["kind","scope","rawSpending","policySha256"] {updated_links["selected"][key]=changed[key].clone();}
    let old_links=serde_json::to_string(links).unwrap();let new_links=serde_json::to_string(&updated_links).unwrap();
    let mut rows=original.to_vec();let mut hashes=BTreeMap::new();
    for row in &mut rows {
        let prior=row.before.clone();row.before=row.before.replace(&old,&new).replace(&old_links,&new_links);
        hashes.insert(hash(prior.as_bytes()),hash(row.before.as_bytes()));
        for phase in row.phase.iter_mut().flatten() {*phase=phase.replace(&old,&new).replace(&old_links,&new_links);}
    }
    for row in &mut rows {for (old,new) in &hashes {for phase in row.phase.iter_mut().flatten() {*phase=phase.replace(old,new);}}}
    rows
}

fn assert_storage(path:&Path,before:&Value) {
    let identity=crate::spending::identity(before["account"].as_str().unwrap(),before["channel"].as_str().unwrap(),
        before["rid"].as_u64().unwrap() as u32,before["server"].as_str().unwrap()).unwrap();
    let journal=Journal::for_role(path,&identity,before["rid"].as_u64().unwrap() as u32,before["server"].as_str().unwrap()).unwrap();
    assert!(matches!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(||journal.recruit_pending())).unwrap(),Err(crate::economic::Error::Storage)));
    let mut policy=crate::spending::Policy::default();policy.day_limit=10_000_000;policy.reserve=0;
    for amount in policy.categories.values_mut(){*amount=10_000_000;}
    let gate=crate::spending::Gate::new(path,"history146-alias",before["channel"].as_str().unwrap(),
        before["rid"].as_u64().unwrap() as u32,before["server"].as_str().unwrap(),policy).unwrap();
    let old=ledger(path);
    assert!(matches!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(||gate.begin("other",1,1_000_000,
        before["timestamp"].as_i64().unwrap(),crate::spending::Options::default()))).unwrap(),Err(crate::spending::Error::Storage)));
    assert_eq!(ledger(path),old);
}

pub(in crate::transport::recruit_native_read::action) fn audit_cleanup(path:&Path,state:&str) {audit(path,"recruit_cleanup_attempts_v1",state);}
fn audit(path:&Path,table:&str,state:&str) {
    let original=records(path);let row=original.iter().find(|row|row.table==table).unwrap();assert_eq!(row.state,state);
    if state=="reserved" {assert!(row.phase.iter().all(Option::is_none));}
    else {assert_eq!(state,"complete");assert!(row.phase.iter().all(Option::is_some));}
    let before:Value=serde_json::from_str(&row.before).unwrap();let policy=original_policy(&before);
    let selected=selection(&before);assert!(selected.get("policySource").is_some());
    let checked=data_check(&before,policy,selected).unwrap();assert!(checked.categories["other"]>=220);
    let entries_before=ledger(path);
    for (name,changed) in variants(policy) {
        let altered=resealed(&original,policy,&changed,&selected["policySource"]);save(path,&altered);
        let target=altered.iter().find(|candidate|candidate.id==row.id&&candidate.table==table).unwrap();
        let altered_before:Value=serde_json::from_str(&target.before).unwrap();
        assert!(data_check(&altered_before,original_policy(&altered_before),selection(&altered_before)).is_err(),"{name}");
        assert_storage(path,&altered_before);assert_eq!(records(path),altered,"scanner repaired {name}");
        assert_eq!(ledger(path),entries_before);save(path,&original);assert_eq!(records(path),original);
    }
    // Missing original proof is fenced, never silently reconstructed from
    // the user's latest protected settings.
    let mut altered=original.clone();let old_links=serde_json::to_string(&selected["policySource"]).unwrap();
    for row in &mut altered {let prior=row.before.clone();
        let key=format!("\"policySource\":{old_links},");
        let last=format!(",\"policySource\":{old_links}");
        row.before=row.before.replace(&key,"").replace(&last,"");
        let old=hash(prior.as_bytes());let new=hash(row.before.as_bytes());
        for phase in row.phase.iter_mut().flatten(){*phase=phase.replace(&old,&new);}
    }
    save(path,&altered);let changed=altered.iter().find(|candidate|candidate.id==row.id&&candidate.table==table).unwrap();
    let missing:Value=serde_json::from_str(&changed.before).unwrap();
    assert!(selection(&missing).get("policySource").is_none());
    assert!(data_check(&missing,original_policy(&missing),selection(&missing)).is_err());
    assert_storage(path,&before);assert_eq!(records(path),altered);save(path,&original);
    assert_eq!(records(path),original);assert_eq!(ledger(path),entries_before);
}

#[tokio::test]
async fn recruit146_actual_paid_gui_reserved_and_complete_policy_mutations_are_fenced_by_common_scanners() {
    let _reset=Reset146;RESERVED_SEEN.with(|v|v.set(0));RESERVED.with(|v|v.set(true));
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
    let run=fixture.run(Route::Paid,Fault::None,None).await;assert_complete(&run,Route::Paid,0);
    assert_eq!(RESERVED_SEEN.with(Cell::get),1);
    audit(&fixture.journal(),"recruit_draw_attempts_v1","complete");
}

#[tokio::test]
async fn recruit146_actual_paid_raw_import_reserved_and_complete_replay_same_original_provenance() {
    let _reset=Reset146;RAW_IMPORT.with(|v|v.set(true));RESERVED.with(|v|v.set(true));RESERVED_SEEN.with(|v|v.set(0));
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
    let run=fixture.run(Route::Paid,Fault::None,None).await;assert_complete(&run,Route::Paid,0);
    assert_eq!(RESERVED_SEEN.with(Cell::get),1);
    let before:Value=serde_json::from_str(&run.rows[0].before).unwrap();assert_eq!(before["policy"]["kind"],"RawImport");
    audit(&fixture.journal(),"recruit_draw_attempts_v1","complete");
}

#[tokio::test]
async fn recruit146_actual_known_paid_original_history_survives_later_current_gui_policy_edit() {
    let _reset=Reset146;let mut fixture=Fixture::new_with_imported_lock(Route::Paid,Purpose::Manual).await;
    let run=fixture.run(Route::Paid,Fault::None,None).await;assert_complete(&run,Route::Paid,0);
    let before:Value=serde_json::from_str(&run.rows[0].before).unwrap();
    let checked=data_check(&before,original_policy(&before),selection(&before)).unwrap();
    save_care(&fixture.settings,0);
    assert_eq!(data_check(&before,original_policy(&before),selection(&before)).unwrap().categories,checked.categories);
    assert!(original_journal(&fixture,&run.rows[0]).recruit_pending().unwrap().is_empty());
    assert_eq!(draw_rows(&fixture.journal()),run.rows);
    audit(&fixture.journal(),"recruit_draw_attempts_v1","complete");
}

#[tokio::test]
async fn recruit146_actual_original_role_zero_is_not_overridden_by_newer_global_paid_policy() {
    let _reset=Reset146;ROLE_SETUP.with(|v|v.set(1));
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
    let run=fixture.run(Route::Paid,Fault::None,None).await;
    assert!(run.trace.draws().is_empty());assert!(run.rows.is_empty());assert!(run.entries.is_empty());
    let report=run.result.as_ref().unwrap();assert!(!report.settled);assert!(!report.pending);
}

#[tokio::test]
async fn recruit146_actual_gui_role_repair_supersedes_raw_role_zero_and_retains_exact_scope() {
    let _reset=Reset146;ROLE_SETUP.with(|v|v.set(2));
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
    let run=fixture.run(Route::Paid,Fault::None,None).await;assert_complete(&run,Route::Paid,0);
    let before:Value=serde_json::from_str(&run.rows[0].before).unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    assert_eq!(before["policy"]["kind"],"ExplicitGuiSave");assert_eq!(before["policy"]["scope"],json!({"role":identity}));
    assert_eq!(data_check(&before,original_policy(&before),selection(&before)).unwrap().categories["other"],440);
    audit(&fixture.journal(),"recruit_draw_attempts_v1","complete");
}
