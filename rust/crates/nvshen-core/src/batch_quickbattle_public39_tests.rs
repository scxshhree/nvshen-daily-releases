mod quickbattle_public39_tests {
use super::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

struct Fixture {
    source: tempfile::TempDir,
    destination: tempfile::TempDir,
    store: crate::settings::Store,
    saved: crate::settings::Snapshot,
    plan: Option<Request>,
}

impl Fixture {
    fn new(row: Value, care: Option<Value>) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&json!({"fastcombat":row})).unwrap(),
        ).unwrap();
        // Original explicit care must exist before import and admission capture.
        if let Some(care) = care {
            std::fs::write(
                source.path().join("unattended_settings.json"),
                serde_json::to_vec(&care).unwrap(),
            ).unwrap();
        }
        let store = crate::settings::Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None,source.path()).unwrap();
        let mut plan = request(destination.path(),12,Mode::Tasks);
        plan.keys = vec!["resources".into(),"fastcombat".into()];
        plan.admission = ExecutionAdmission::load(
            &store,saved.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3"),
        ).unwrap();
        Self {source,destination,store,saved,plan:Some(plan)}
    }

    fn snapshots(&self) -> Vec<(PathBuf,Option<Vec<u8>>)> {
        [
            self.source.path().join("task_params.json"),
            self.source.path().join("unattended_settings.json"),
            self.source.path().join("unattended.json"),
            self.destination.path().join("settings.protected"),
        ].into_iter().map(|path| {
            let raw = optional_bytes(&path);
            (path,raw)
        }).collect()
    }

    fn unchanged(&self, snapshots: &[(PathBuf,Option<Vec<u8>>)]) {
        for (path,before) in snapshots {
            assert_eq!(&optional_bytes(path),before,"{}",path.display());
        }
        for folder in [self.source.path(),self.destination.path()] {
            for name in [
                "diamond_spending.sqlite3","diamond_spending.sqlite3-wal",
                "diamond_spending.sqlite3-shm","diamond_spending.sqlite3-journal",
                "free-rewards-v1.sqlite3","run-history-v1.sqlite3",
            ] {
                assert!(!folder.join(name).exists(),"preflight created {name}");
            }
        }
    }

    fn reject(mut self) {
        let before = self.snapshots();
        rejected_before_factory(self.plan.take().unwrap());
        self.unchanged(&before);
    }
}

fn optional_bytes(path: &Path) -> Option<Vec<u8>> {
    match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind()==std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("fixture bytes unavailable: {error}"),
    }
}

fn reaches_factory(plan: Request) {
    let factories = Arc::new(AtomicUsize::new(0));
    let calls = factories.clone();
    let controller = Controller::with_factory(Arc::new(move || {
        calls.fetch_add(1,Ordering::SeqCst);
        Err("quickbattle39 fixture stops before constructing any driver".into())
    }));
    assert_eq!(
        controller.start(plan).unwrap_err(),
        "quickbattle39 fixture stops before constructing any driver"
    );
    assert_eq!(factories.load(Ordering::SeqCst),1);
    assert!(!controller.state.lock().unwrap().snapshot.active);
}

#[test]
fn public_batch39_all_twelve_bound_roles_admit_saved_zero_dry_free_and_paid_fifty() {
    for (row,care) in [
        (json!({"times":0,"stop_on_empty":false,"buy_50":true}),None),
        (json!({"times":3,"dry_run":true,"buy_50":true}),None),
        (json!({"times":2,"stop_on_empty":false,"buy_50":false}),None),
        (json!({"times":5,"stop_on_empty":true,"buy_50":true}),Some(crate::care::defaults())),
    ] {
        let mut fixture = Fixture::new(row,care);
        let before = fixture.snapshots();
        let plan = fixture.plan.as_ref().unwrap();
        assert_eq!(plan.accounts.len(),12);
        assert_eq!(plan.concurrency,12);
        let mut roles = HashSet::new();
        for (summary,account) in plan.accounts.iter() {
            let binding = account.binding.as_ref().unwrap();
            assert_eq!(summary.primary_role.as_ref(),Some(binding));
            assert!(roles.insert((binding.rid,binding.server_id.clone())));
        }
        assert!(plan.validate().is_ok());
        reaches_factory(fixture.plan.take().unwrap());
        fixture.unchanged(&before);
    }
}

#[test]
fn public_batch39_new_gui_save_recaptures_current_options_and_rejects_old_admission() {
    for patch in [
        json!({"times":4,"stop_on_empty":false,"buy_50":true}),
        json!({"times":0,"buy_50":true}),
        json!({"times":3,"buy_50":false}),
    ] {
        let mut fixture = Fixture::new(
            json!({"times":5,"stop_on_empty":true,"buy_50":true,"opaque":{"future":17}}),
            Some(crate::care::defaults()),
        );
        let source_before = std::fs::read(fixture.source.path().join("task_params.json")).unwrap();
        let saved = fixture.store.save_task(
            fixture.saved.revision.as_deref(),"fastcombat",patch.clone(),
        ).unwrap();
        let after_save = fixture.snapshots();
        rejected_before_factory(fixture.plan.take().unwrap());
        fixture.unchanged(&after_save);
        let mut fresh = request(fixture.destination.path(),12,Mode::Tasks);
        fresh.keys = vec!["resources".into(),"fastcombat".into()];
        fresh.admission = ExecutionAdmission::load(
            &fixture.store,saved.revision.as_deref(),
            &fixture.destination.path().join("free-rewards-v1.sqlite3"),
        ).unwrap();
        let options = fresh.admission.quickbattle_options().unwrap();
        assert_eq!(options.times,patch["times"].as_u64().unwrap() as u8);
        assert_eq!(options.buy_50,patch["buy_50"].as_bool().unwrap());
        if let Some(stop_on_empty) = patch["stop_on_empty"].as_bool() {
            assert_eq!(options.stop_on_empty,stop_on_empty);
        }
        assert!(fresh.validate().is_ok());
        reaches_factory(fresh);
        fixture.unchanged(&after_save);
        assert_eq!(
            std::fs::read(fixture.source.path().join("task_params.json")).unwrap(),
            source_before,
        );
    }
}

#[test]
fn public_batch39_malformed_saved_rows_fail_before_driver_creation_without_rewriting() {
    for row in [
        Value::Null,json!([]),json!({"times":true}),json!({"times":-1}),
        json!({"times":12}),json!({"times":"5"}),json!({"stop_on_empty":0}),
        json!({"buy_50":1}),json!({"dry_run":"false"}),
    ] {
        Fixture::new(row,Some(crate::care::defaults())).reject();
    }
}

#[test]
fn public_batch39_missing_explicit_original_paid_policy_never_uses_import_defaults() {
    let mut missing_spending = crate::care::defaults();
    missing_spending.as_object_mut().unwrap().remove("spending");
    let mut missing_category = crate::care::defaults();
    missing_category["spending"]["categories"].as_object_mut().unwrap().remove("quickbattle");
    let mut last_profile = crate::care::defaults();
    let last_identity = crate::spending::identity("fixture11","gjx",12,"ns_300").unwrap();
    let mut profile = crate::care::defaults();
    profile.as_object_mut().unwrap().remove("roles");
    profile.as_object_mut().unwrap().remove("spending");
    last_profile["roles"][last_identity.as_str()] = profile;
    for care in [None,Some(missing_spending),Some(missing_category),Some(last_profile)] {
        Fixture::new(
            json!({"times":1,"stop_on_empty":true,"buy_50":true}),care,
        ).reject();
    }
}

#[test]
fn public_batch39_later_role_alias_unknown_or_old_pending_receipt_blocks_every_factory() {
    for alias in ["fastcombat","fx_fast","fx_fastcombat"] {
        let mut fixture = Fixture::new(json!({"times":2,"buy_50":false}),None);
        let plan = fixture.plan.as_ref().unwrap();
        let (_,last) = plan.accounts.last().unwrap();
        let role = last.binding.as_ref().unwrap();
        let identity = crate::spending::identity(
            &last.account,last.channel.id(),role.rid,&role.server_id,
        ).unwrap();
        let raw = serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{
            (identity):{"daily_state":"done","daily_blocked":{(alias):"last role unknown"}}
        }})).unwrap();
        let path = fixture.source.path().join("unattended.json");
        std::fs::write(&path,&raw).unwrap();
        let before = fixture.snapshots();
        rejected_before_factory(fixture.plan.take().unwrap());
        fixture.unchanged(&before);
        assert_eq!(std::fs::read(path).unwrap(),raw);
    }
    let mut fixture = Fixture::new(
        json!({"times":2,"buy_50":true}),Some(crate::care::defaults()),
    );
    let plan = fixture.plan.as_ref().unwrap();
    let (_,last) = plan.accounts.last().unwrap();
    let role = last.binding.as_ref().unwrap();
    assert_eq!(role.server_id,"ns_300");
    use sha2::{Digest,Sha256};
    let python_json = format!("[{}, {}]",role.rid,serde_json::to_string(&role.server_id).unwrap());
    let role_hash = format!("{:x}",Sha256::digest(python_json.as_bytes()));
    let directory = fixture.source.path().join("quick_battle_receipts");
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join(format!("{role_hash}.json"));
    let raw = serde_json::to_vec(&json!({
        "schema":1,"identity":[role.rid,role.server_id],"confirmed":[],
        "pending":{"day":"2020-01-01","cost":50}
    })).unwrap();
    std::fs::write(&path,&raw).unwrap();
    let before = fixture.snapshots();
    rejected_before_factory(fixture.plan.take().unwrap());
    fixture.unchanged(&before);
    assert_eq!(std::fs::read(path).unwrap(),raw);
}

#[test]
fn public_batch39_source_or_saved_revision_drift_is_rejected_before_any_driver() {
    for drift in ["source","revision"] {
        let fixture = Fixture::new(
            json!({"times":2,"buy_50":true}),Some(crate::care::defaults()),
        );
        if drift=="source" {
            let path = fixture.source.path().join("task_params.json");
            let mut raw = std::fs::read(&path).unwrap();
            raw.push(b' ');
            std::fs::write(path,raw).unwrap();
        } else {
            fixture.store.save_task(
                fixture.saved.revision.as_deref(),"fastcombat",json!({"times":0}),
            ).unwrap();
        }
        fixture.reject();
    }
}

#[test]
fn public_batch39_duplicate_unsupported_or_unbound_later_roles_fail_before_factory() {
    assert!(crate::plan(&["guildbox".into()]).unwrap().runnable);
    for key in ["fastcombat","crossarena","guildrace","guildwar","recruit","fx_fast"] {
        let mut fixture = Fixture::new(json!({"times":0}),None);
        fixture.plan.as_mut().unwrap().keys.push(key.into());
        fixture.reject();
    }
    for fault in ["duplicate-role","unbound","mismatch"] {
        let mut fixture = Fixture::new(json!({"times":0}),None);
        let plan = fixture.plan.as_mut().unwrap();
        if fault=="duplicate-role" {
            let role = plan.accounts[0].1.binding.clone();
            plan.accounts[11].1.binding = role.clone();
            plan.accounts[11].0.primary_role = role;
        } else if fault=="unbound" {
            plan.accounts[11].1.binding = None;
        } else {
            plan.accounts[11].0.primary_role.as_mut().unwrap().rid += 1;
        }
        fixture.reject();
    }
}
}
