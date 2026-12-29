use super::*;
use crate::{
    accounts::{Binding, EditAccount, NewAccount},
    economic_callers::{ExecutionAdmission, stonedun_origin06::StonedunFundingSpec},
    login::Channel,
};

const FIRST: &str = "origin06-first";
const SECOND: &str = "origin06-second";
const SECRET: &str = "origin06-synthetic-account-secret";

fn first_role() -> Role {
    Role { rid:47, server_id:"ns_300".into(), name:"Origin Forty Seven".into(), level:110 }
}
fn second_role() -> Role {
    Role { rid:48, server_id:"ns_301".into(), name:"Origin Forty Eight".into(), level:110 }
}
fn identity() -> String {
    crate::spending::identity(FIRST, "gjx", first_role().rid, &first_role().server_id).unwrap()
}
fn explicit_care() -> Value {
    let mut care = crate::care::defaults();
    care["spending"]["day_limit"] = json!(4321);
    care["spending"]["reserve"] = json!(321);
    care["spending"]["categories"]["stargod"] = json!(700);
    care
}
fn original_options() -> Value {
    json!({"star_full":true,"sweep":true,"types":[6,1],"wait_seconds":121,
        "future":{"retained":"origin06-future-option","sequence":[3,2,1]}})
}

struct Fixture {
    root: tempfile::TempDir,
    source: PathBuf,
    store: Store,
    revision: String,
    accounts: crate::accounts::Store,
    saved_accounts: crate::accounts::Snapshot,
    guard: AccountGuard,
    other_guard: AccountGuard,
    execution: ExecutionAdmission,
    admission: Admission,
}

impl Fixture {
    fn new(care: Option<Value>, options: Value) -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("original-legacy");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"),
            serde_json::to_vec(&json!({"stonedun":options})).unwrap()).unwrap();
        if let Some(care) = care {
            fs::write(source.join("unattended_settings.json"),
                serde_json::to_vec(&care).unwrap()).unwrap();
        }
        let store = Store::new(root.path().join("settings.protected"));
        let revision = store.import_folder(None, &source).unwrap().revision.unwrap();
        let accounts = crate::accounts::Store::new(root.path().join("accounts.json"));
        let mut first = NewAccount::temporary(FIRST.into(), SECRET.into(), Channel::Gjx);
        first.binding = Some(Binding::from(&first_role()));
        let saved = accounts.add(None, first).unwrap();
        let mut second = NewAccount::temporary(
            SECOND.into(), "origin06-other-secret".into(), Channel::H365,
        );
        second.binding = Some(Binding::from(&second_role()));
        let saved_accounts = accounts.add(saved.revision.as_deref(), second).unwrap();
        let ids: Vec<_> = saved_accounts.accounts.iter().map(|row|row.id.clone()).collect();
        let selected = accounts.select_batch(saved_accounts.revision.as_deref(), &ids).unwrap();
        let first_id = saved_accounts.accounts.iter().find(|row|row.account == FIRST).unwrap().id.clone();
        let second_id = saved_accounts.accounts.iter().find(|row|row.account == SECOND).unwrap().id.clone();
        let guard = selected.guard_for(&first_id).unwrap().unwrap();
        let other_guard = selected.guard_for(&second_id).unwrap().unwrap();
        let execution = ExecutionAdmission::load(
            &store, Some(&revision), &root.path().join("free-rewards-v1.sqlite3"),
        ).unwrap();
        let admission = execution.stonedun_admission(
            &guard, FIRST, "gjx", &first_role(),
        ).unwrap();
        Self {
            root, source, store, revision, accounts, saved_accounts,
            guard, other_guard, execution, admission,
        }
    }

    fn explicit() -> Self {
        Self::new(Some(explicit_care()), original_options())
    }

    fn funding(&self) -> Result<StonedunFundingSpec> {
        self.execution.stonedun_funding_spec(&self.admission, &self.guard)
    }

    fn recapture_guard(&self) -> AccountGuard {
        let row = self.saved_accounts.accounts.iter().find(|row|row.account == FIRST).unwrap();
        self.accounts.select_batch(
            self.saved_accounts.revision.as_deref(), std::slice::from_ref(&row.id),
        ).unwrap().guard_for(&row.id).unwrap().unwrap()
    }

    fn reload(&mut self, revision: String) {
        self.revision = revision;
        self.execution = ExecutionAdmission::load(
            &self.store, Some(&self.revision), &self.root.path().join("free-rewards-v1.sqlite3"),
        ).unwrap();
        self.admission = self.execution.stonedun_admission(
            &self.guard, FIRST, "gjx", &first_role(),
        ).unwrap();
    }

    fn assert_no_ledger(&self) {
        for name in ["diamond_spending.sqlite3", "free-rewards-v1.sqlite3"] {
            assert!(!self.source.join(name).exists(), "{name}");
            assert!(!self.root.path().join(name).exists(), "{name}");
        }
    }
}

#[test]
fn origin06_account_marker_is_the_original_selected_library_path_and_revision() {
    let fixture = Fixture::explicit();
    let marker = fixture.guard.stonedun_source_marker(FIRST, "gjx", &first_role()).unwrap();
    assert_eq!(marker.path(), fixture.root.path().join("accounts.json"));
    assert_eq!(Some(marker.sha256()), fixture.saved_accounts.revision.as_deref());
    assert_eq!(marker.sha256(), digest(&fs::read(marker.path()).unwrap()));
    marker.check_current(&fixture.guard, FIRST, "gjx", &first_role()).unwrap();
    assert!(marker.check_result_custody(
        &fixture.other_guard, FIRST, "gjx", &first_role(),
    ).is_err());
    fixture.assert_no_ledger();
}

#[test]
fn origin06_account_marker_refuses_equal_data_recapture_and_wrong_original_role() {
    let fixture = Fixture::explicit();
    let marker = fixture.guard.stonedun_source_marker(FIRST, "gjx", &first_role()).unwrap();
    let equal = fixture.recapture_guard();
    assert!(!fixture.guard.same(&equal));
    assert!(marker.check_result_custody(&equal, FIRST, "gjx", &first_role()).is_err());
    for role in [
        Role {rid:49,..first_role()},
        Role {server_id:"ns_301".into(),..first_role()},
        Role {name:"Changed".into(),..first_role()},
    ] {
        assert!(marker.check_result_custody(&fixture.guard, FIRST, "gjx", &role).is_err());
    }
    assert!(marker.check_result_custody(&fixture.guard, SECOND, "gjx", &first_role()).is_err());
    assert!(marker.check_result_custody(&fixture.guard, FIRST, "h365", &first_role()).is_err());
    marker.check_result_custody(&fixture.guard.clone(), FIRST, "gjx", &first_role()).unwrap();
}

#[test]
fn origin06_settings_marker_hashes_retained_original_protected_bytes() {
    let fixture = Fixture::explicit();
    let sources = fixture.admission.source_markers_current().unwrap();
    assert_eq!(sources.settings().path(), fixture.root.path().join("settings.protected"));
    assert_eq!(sources.settings().sha256(), fixture.revision);
    assert_eq!(sources.settings().sha256(), digest(&fs::read(sources.settings().path()).unwrap()));
    assert_eq!(sources.accounts().sha256(), fixture.saved_accounts.revision.as_deref().unwrap());
    assert_eq!(sources.imported().unwrap().path(), fixture.source.canonicalize().unwrap());
}

#[test]
fn origin06_import_marker_is_exact_canonical_typed_schema_two_proof_tuple() {
    let fixture = Fixture::explicit();
    let sources = fixture.admission.source_markers_current().unwrap();
    let original = &fixture.admission.0.original;
    let proof = original.0.import_proof.as_ref().unwrap();
    let raw = serde_json::to_vec(&("stonedun-import-provenance-v1", proof)).unwrap();
    assert_eq!(sources.imported().unwrap().sha256(), digest(&raw));
    let repeat = fixture.admission.source_markers_current().unwrap();
    assert_eq!(sources.imported(), repeat.imported());
    let reloaded = Original::capture_at_load(
        &fixture.store, Some(&fixture.revision), Some(&fixture.source.canonicalize().unwrap()),
    ).unwrap();
    assert!(!reloaded.same(original));
    let bound = reloaded.bind(&fixture.guard, FIRST, "gjx", &first_role()).unwrap();
    assert_eq!(bound.source_markers_current().unwrap().imported(), sources.imported());
    assert!(sources.check_result_custody(&bound, &fixture.guard).is_err());
}

#[test]
fn origin06_source_marker_tampering_is_not_accepted_even_for_the_same_owner() {
    let fixture = Fixture::explicit();
    let sources = fixture.admission.source_markers_current().unwrap();
    let mut changed = sources.clone();
    changed.settings.sha256 = "0".repeat(64);
    assert!(changed.check_result_custody(&fixture.admission, &fixture.guard).is_err());
    let mut changed = sources.clone();
    changed.imported.as_mut().unwrap().path = fixture.root.path().join("other-original");
    assert!(changed.check_result_custody(&fixture.admission, &fixture.guard).is_err());
    let mut changed = sources;
    changed.imported.as_mut().unwrap().sha256 = "f".repeat(64);
    assert!(changed.check_result_custody(&fixture.admission, &fixture.guard).is_err());
}

#[test]
fn origin06_unknown_and_defaulted_saved_options_are_preserved_without_projection() {
    let fixture = Fixture::explicit();
    let context = fixture.execution.stonedun_source_context(
        &fixture.admission, &fixture.guard,
    ).unwrap();
    let options = context.options().saved_values();
    assert_eq!(options, fixture.admission.options().saved_values());
    assert_eq!(options["types"], json!([6,1]));
    assert_eq!(options["wait_seconds"], 121);
    assert_eq!(options["future"], original_options()["future"]);
    assert_eq!(options["clear_free"], true);
    assert_eq!(options["max_sweep"], 6);
    assert_eq!(fixture.store.snapshot().unwrap().params["stonedun"].get("future"), None);
}

#[test]
fn origin06_free_source_context_does_not_require_any_original_spending_file() {
    let fixture = Fixture::new(None, original_options());
    let context = fixture.execution.stonedun_source_context(
        &fixture.admission, &fixture.guard,
    ).unwrap();
    context.check_current().unwrap();
    assert!(fixture.funding().is_err());
    fixture.execution.select(&[]).unwrap();
    context.check_result_custody().unwrap();
    fixture.assert_no_ledger();
}

#[test]
fn origin06_missing_or_incomplete_explicit_policy_only_refuses_paid_specification() {
    for missing in ["spending", "stargod", "quickbattle"] {
        let mut care = explicit_care();
        if missing == "spending" {
            care.as_object_mut().unwrap().remove("spending");
        } else {
            care["spending"]["categories"].as_object_mut().unwrap().remove(missing);
        }
        // Original Store normalization is allowed; provenance must not borrow its defaults.
        let fixture = Fixture::new(Some(care), original_options());
        let context = fixture.execution.stonedun_source_context(
            &fixture.admission, &fixture.guard,
        ).unwrap();
        context.check_current().unwrap();
        assert!(fixture.funding().is_err(), "{missing}");
        fixture.execution.select(&[]).unwrap();
        fixture.assert_no_ledger();
    }
}

#[test]
fn origin06_explicit_global_policy_and_exact_hash_are_retained_without_a_ledger() {
    let fixture = Fixture::explicit();
    let protected = fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let source = fs::read(fixture.source.join("unattended_settings.json")).unwrap();
    let spec = fixture.funding().unwrap();
    assert_eq!(spec.category(), "stargod");
    assert_eq!(spec.policy().day_limit, 4321);
    assert_eq!(spec.policy().reserve, 321);
    assert_eq!(spec.policy().categories["stargod"], 700);
    assert_eq!(spec.identity(), identity());
    assert_eq!(spec.role().rid, first_role().rid);
    assert_eq!(spec.role().server_id, first_role().server_id);
    assert_eq!(spec.journal_path(), fixture.source.canonicalize().unwrap().join("diamond_spending.sqlite3"));
    let raw = serde_json::to_vec(spec.policy()).unwrap();
    assert_eq!(spec.policy_sha256(), format!("{:X}", Sha256::digest(&raw)));
    assert_eq!(spec.options().saved_values(), fixture.admission.options().saved_values());
    spec.check_current().unwrap();
    assert_eq!(fs::read(fixture.root.path().join("settings.protected")).unwrap(), protected);
    assert_eq!(fs::read(fixture.source.join("unattended_settings.json")).unwrap(), source);
    fixture.assert_no_ledger();
}

#[test]
fn origin06_role_policy_precedes_global_without_affecting_the_other_native_role() {
    let mut care = explicit_care();
    let mut profile = explicit_care();
    profile.as_object_mut().unwrap().remove("roles");
    profile["spending"]["day_limit"] = json!(9876);
    profile["spending"]["categories"]["stargod"] = json!(600);
    care["roles"][identity()] = profile;
    let fixture = Fixture::new(Some(care), original_options());
    let first = fixture.funding().unwrap();
    let other = fixture.execution.stonedun_admission(
        &fixture.other_guard, SECOND, "h365", &second_role(),
    ).unwrap();
    let second = fixture.execution.stonedun_funding_spec(&other, &fixture.other_guard).unwrap();
    assert_eq!(first.policy().day_limit, 9876);
    assert_eq!(first.policy().categories["stargod"], 600);
    assert_eq!(second.policy().day_limit, 4321);
    assert_eq!(second.policy().categories["stargod"], 700);
    assert_ne!(first.identity(), second.identity());
    assert_ne!(first.role().rid, second.role().rid);
    assert!(first.require_owners(&fixture.execution, &other, &fixture.other_guard).is_err());
    fixture.assert_no_ledger();
}

#[test]
fn origin06_selected_profile_without_explicit_spending_cannot_borrow_global_policy() {
    let mut care = explicit_care();
    let mut profile = explicit_care();
    profile.as_object_mut().unwrap().remove("roles");
    profile.as_object_mut().unwrap().remove("spending");
    care["roles"][identity()] = profile;
    let fixture = Fixture::new(Some(care), original_options());
    fixture.execution.stonedun_source_context(&fixture.admission, &fixture.guard).unwrap()
        .check_current().unwrap();
    assert!(fixture.funding().is_err());
}

#[test]
fn origin06_saved_policy_change_before_capture_does_not_become_original_policy() {
    let mut fixture = Fixture::explicit();
    let mut changed = explicit_care();
    changed["spending"]["categories"]["stargod"] = json!(650);
    let saved = fixture.store.save_care(Some(&fixture.revision), None, changed).unwrap();
    fixture.reload(saved.revision.unwrap());
    fixture.execution.stonedun_source_context(&fixture.admission, &fixture.guard).unwrap()
        .check_current().unwrap();
    assert!(fixture.funding().is_err());
    fixture.assert_no_ledger();
}

#[test]
fn origin06_equal_data_recaptured_execution_or_bound_admission_cannot_replace_owner() {
    let fixture = Fixture::explicit();
    let context = fixture.execution.stonedun_source_context(&fixture.admission, &fixture.guard).unwrap();
    let spec = fixture.funding().unwrap();
    let new_execution = ExecutionAdmission::load(
        &fixture.store, Some(&fixture.revision), &fixture.root.path().join("free-rewards-v1.sqlite3"),
    ).unwrap();
    let new_admission = new_execution.stonedun_admission(
        &fixture.guard, FIRST, "gjx", &first_role(),
    ).unwrap();
    let bound_again = fixture.execution.stonedun_admission(
        &fixture.guard, FIRST, "gjx", &first_role(),
    ).unwrap();
    let new_account = fixture.recapture_guard();
    assert!(context.require_owners(&new_execution, &fixture.admission, &fixture.guard).is_err());
    assert!(context.require_owners(&fixture.execution, &bound_again, &fixture.guard).is_err());
    assert!(context.require_owners(&fixture.execution, &fixture.admission, &new_account).is_err());
    assert!(spec.require_owners(&new_execution, &new_admission, &fixture.guard).is_err());
    assert!(spec.require_owners(&fixture.execution, &bound_again, &fixture.guard).is_err());
    assert!(spec.require_owners(&fixture.execution, &fixture.admission, &new_account).is_err());
    spec.require_owners(
        &fixture.execution.clone(), &fixture.admission.clone(), &fixture.guard.clone(),
    ).unwrap();
}

#[test]
fn origin06_paid_options_are_not_inferred_from_a_valid_saved_policy() {
    for options in [
        json!({"star_full":false}),
        json!({"sweep":false}),
        json!({"types":[1]}),
        json!({"max_sweep":0}),
        json!({"dry_run":true}),
    ] {
        let fixture = Fixture::new(Some(explicit_care()), options);
        fixture.execution.stonedun_source_context(&fixture.admission, &fixture.guard).unwrap()
            .check_current().unwrap();
        assert!(fixture.funding().is_err());
        fixture.assert_no_ledger();
    }
}

#[test]
fn origin06_original_custody_survives_real_source_edits_and_deletion_without_reread() {
    for mode in ["edit", "delete"] {
        let fixture = Fixture::explicit();
        let context = fixture.execution.stonedun_source_context(&fixture.admission, &fixture.guard).unwrap();
        let spec = fixture.funding().unwrap();
        let imported = spec.sources().imported().unwrap().clone();
        let target = fixture.source.join("unattended_settings.json");
        if mode == "edit" {
            fs::write(&target, b"not-current-json").unwrap();
        } else {
            fs::remove_file(&target).unwrap();
        }
        assert!(context.check_current().is_err());
        assert!(spec.check_current().is_err());
        context.check_result_custody().unwrap();
        spec.check_result_custody().unwrap();
        assert_eq!(spec.sources().imported(), Some(&imported));
        fixture.assert_no_ledger();
    }
}

#[test]
fn origin06_original_custody_survives_actual_account_store_edit_and_deletion() {
    for mode in ["edit", "delete"] {
        let fixture = Fixture::explicit();
        let spec = fixture.funding().unwrap();
        let marker = spec.sources().accounts().clone();
        if mode == "edit" {
            let row = fixture.saved_accounts.accounts.iter().find(|row|row.account == FIRST).unwrap();
            fixture.accounts.edit(fixture.saved_accounts.revision.as_deref(), &row.id, EditAccount {
                account:row.account.clone(), channel:row.channel, note:"edited-current-note".into(),
                enabled:row.enabled, password:None, clear_binding:false,
            }).unwrap();
        } else {
            fs::remove_file(fixture.root.path().join("accounts.json")).unwrap();
        }
        assert!(spec.check_current().is_err());
        spec.check_result_custody().unwrap();
        marker.check_result_custody(&fixture.guard, FIRST, "gjx", &first_role()).unwrap();
        assert_eq!(marker.sha256(), fixture.saved_accounts.revision.as_deref().unwrap());
        fixture.assert_no_ledger();
    }
}

#[test]
fn origin06_original_custody_survives_actual_protected_store_edit_and_deletion() {
    for mode in ["edit", "delete"] {
        let fixture = Fixture::explicit();
        let spec = fixture.funding().unwrap();
        let marker = spec.sources().settings().clone();
        if mode == "edit" {
            fixture.store.save_task(Some(&fixture.revision), "stonedun", json!({"max_sweep":0})).unwrap();
        } else {
            fs::remove_file(fixture.root.path().join("settings.protected")).unwrap();
        }
        assert!(spec.check_current().is_err());
        spec.check_result_custody().unwrap();
        assert_eq!(spec.sources().settings(), &marker);
        assert_eq!(marker.sha256(), fixture.revision);
        fixture.assert_no_ledger();
    }
}

#[test]
fn origin06_pending_publication_marker_blocks_current_but_not_original_custody() {
    let fixture = Fixture::explicit();
    let context = fixture.execution.stonedun_source_context(&fixture.admission, &fixture.guard).unwrap();
    let spec = fixture.funding().unwrap();
    let marker = fixture.root.path().join("settings.protected.publication-pending.json");
    fs::write(&marker, b"unresolved-actual-publication").unwrap();
    assert!(context.check_current().is_err());
    assert!(spec.check_current().is_err());
    context.check_result_custody().unwrap();
    spec.check_result_custody().unwrap();
    assert_eq!(fs::read(&marker).unwrap(), b"unresolved-actual-publication");
}

#[test]
fn origin06_new_unknown_caretaker_is_not_cleared_by_source_or_funding_checks() {
    let fixture = Fixture::explicit();
    let spec = fixture.funding().unwrap();
    let path = fixture.source.join("unattended.json");
    let raw = serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{(identity()):{
        "daily_state":"done","daily_blocked":{"stonedun":"unknown-native-attempt"}
    }}})).unwrap();
    fs::write(&path, &raw).unwrap();
    assert!(spec.check_current().is_err());
    assert!(fixture.funding().is_err());
    spec.check_result_custody().unwrap();
    assert_eq!(fs::read(&path).unwrap(), raw);
    fixture.assert_no_ledger();
}

#[test]
fn origin06_policy_or_hash_tampering_cannot_become_original_funding_data() {
    let fixture = Fixture::explicit();
    let spec = fixture.funding().unwrap();
    let mut policy = spec.policy().clone();
    policy.categories.insert("stargod".into(), 701);
    assert!(fixture.admission.check_original_stargod_policy(&policy, spec.policy_sha256()).is_err());
    assert!(fixture.admission.check_original_stargod_policy(spec.policy(), &"0".repeat(64)).is_err());
    fixture.admission.check_original_stargod_policy(spec.policy(), spec.policy_sha256()).unwrap();
}

#[test]
fn origin06_source_debug_markers_expose_no_secret_ciphertext_or_raw_options() {
    let fixture = Fixture::explicit();
    let context = fixture.execution.stonedun_source_context(&fixture.admission, &fixture.guard).unwrap();
    let spec = fixture.funding().unwrap();
    let debug = format!("{:?} {:?} {:?}", context.sources(), context, spec);
    for forbidden in [
        SECRET, "origin06-other-secret", "dpapi-user-v1:", "passwordProtected",
        "origin06-future-option", "rawProtectedRow", "normalizedRow", FIRST, SECOND,
    ] {
        assert!(!debug.contains(forbidden), "{forbidden}");
    }
    assert!(debug.contains(context.sources().accounts().sha256()));
    assert!(!debug.contains(&String::from_utf8_lossy(
        &fs::read(fixture.root.path().join("settings.protected")).unwrap(),
    ).to_string()));
}

#[test]
fn origin06_old_protected_document_without_import_proof_cannot_mint_source_authority() {
    let fixture = Fixture::explicit();
    let saved = fixture.store.update(Some(&fixture.revision), |document| {
        document.stonedun_import = None;
        Ok(())
    }).unwrap();
    let execution = ExecutionAdmission::load(
        &fixture.store, saved.revision.as_deref(),
        &fixture.root.path().join("free-rewards-v1.sqlite3"),
    ).unwrap();
    execution.select(&[]).unwrap();
    assert!(execution.stonedun_admission(
        &fixture.guard, FIRST, "gjx", &first_role(),
    ).is_err());
    fixture.admission.check_result_custody().unwrap();
    fixture.assert_no_ledger();
}

#[test]
fn origin06_explicit_zero_policy_is_retained_instead_of_refilled_from_defaults() {
    let mut care = explicit_care();
    care["spending"]["day_limit"] = json!(0);
    care["spending"]["categories"]["stargod"] = json!(0);
    let fixture = Fixture::new(Some(care), original_options());
    let spec = fixture.funding().unwrap();
    assert_eq!(spec.policy().day_limit, 0);
    assert_eq!(spec.policy().categories["stargod"], 0);
    spec.check_current().unwrap();
    fixture.assert_no_ledger();
}

#[test]
fn origin06_equal_byte_protected_replacement_refuses_current_but_keeps_original_marker() {
    let fixture = Fixture::explicit();
    let spec = fixture.funding().unwrap();
    let path = fixture.root.path().join("settings.protected");
    let raw = fs::read(&path).unwrap();
    let old = fixture.root.path().join("original-protected-retained");
    fs::rename(&path, &old).unwrap();
    fs::write(&path, &raw).unwrap();
    assert_eq!(fs::read(&path).unwrap(), raw);
    assert!(spec.check_current().is_err());
    spec.check_result_custody().unwrap();
    assert_eq!(spec.sources().settings().sha256(), fixture.revision);
    assert_eq!(fs::read(&old).unwrap(), raw);
}

#[test]
fn origin06_relative_store_retains_absolute_publication_marker_without_chdir() {
    let cwd = std::env::current_dir().unwrap();
    let root = tempfile::Builder::new()
        .prefix("origin06-relative-marker-")
        .tempdir_in(&cwd)
        .unwrap();
    let relative_root = root.path().strip_prefix(&cwd).unwrap().to_path_buf();
    assert!(!relative_root.is_absolute());
    let source = root.path().join("original-legacy");
    fs::create_dir(&source).unwrap();
    fs::write(
        source.join("task_params.json"),
        serde_json::to_vec(&json!({"stonedun": original_options()})).unwrap(),
    ).unwrap();
    let relative_path = relative_root.join("settings.protected");
    let store = Store::new(relative_path.clone());
    let revision = store.import_folder(None, &source).unwrap().revision.unwrap();
    let canonical_source = source.canonicalize().unwrap();
    let mut original = Original::capture_at_load(
        &store, Some(&revision), Some(&canonical_source),
    ).unwrap();
    let protected_path = std::path::absolute(&relative_path).unwrap();
    assert_eq!(original.0.store.path, relative_path);
    assert_eq!(original.0.protected_path, protected_path);
    assert!(original.0.protected_path.is_absolute());
    original.recheck_current().unwrap();

    let marker = protected_path.with_file_name(
        "settings.protected.publication-pending.json",
    );
    let pending = b"origin06-retained-absolute-publication";
    fs::write(&marker, pending).unwrap();
    assert!(Original::capture_at_load(
        &store, Some(&revision), Some(&canonical_source),
    ).is_err());
    assert!(original.recheck_current().is_err());
    original.check_result_custody().unwrap();

    let decoy_dir = root.path().join("clean-store-routing");
    fs::create_dir(&decoy_dir).unwrap();
    let decoy_path = relative_root.join("clean-store-routing/settings.protected");
    crate::settings::publication::check_clear(&decoy_path).unwrap();
    std::sync::Arc::get_mut(&mut original.0).unwrap().store.path = decoy_path.clone();
    assert_eq!(original.0.store.path, decoy_path);
    assert_eq!(original.0.protected_path, protected_path);
    original.0.protected.recheck().unwrap();
    assert!(original.recheck_current().is_err());
    original.check_result_custody().unwrap();
    assert_eq!(fs::read(&marker).unwrap(), pending);
    assert_eq!(std::env::current_dir().unwrap(), cwd);
    assert!(!source.join("diamond_spending.sqlite3").exists());
    assert!(!source.join("free-rewards-v1.sqlite3").exists());
    assert!(!root.path().join("diamond_spending.sqlite3").exists());
    assert!(!root.path().join("free-rewards-v1.sqlite3").exists());
}
#[test]
fn stonedun15_document_is_the_same_original_decoded_owner_not_a_current_or_foreign_cache() {
    let fixture = Fixture::explicit();
    let original = &fixture.admission.0.original;
    let first = retained_document(original).unwrap();
    let bytes = serde_json::to_vec(first).unwrap();
    crate::settings::stonedun_legacy_owner::reset_decoded_documents();
    for _ in 0..8 {
        assert!(std::ptr::eq(first, retained_document(original).unwrap()));
        original.recheck_current().unwrap();
        assert_eq!(serde_json::to_vec(retained_document(original).unwrap()).unwrap(), bytes);
    }
    assert_eq!(crate::settings::stonedun_legacy_owner::decoded_documents(),0);
    let other = Fixture::explicit();
    assert!(!std::ptr::eq(first, retained_document(&other.admission.0.original).unwrap()));
    assert!(!original.same(&other.admission.0.original));
    fixture.assert_no_ledger();
    other.assert_no_ledger();
}

#[test]
fn stonedun15_retained_document_and_paid_policy_do_not_authorize_changed_current_settings() {
    let fixture = Fixture::explicit();
    let spec = fixture.funding().unwrap();
    let original = &fixture.admission.0.original;
    let first = retained_document(original).unwrap();
    let bytes = serde_json::to_vec(first).unwrap();
    let policy = serde_json::to_vec(spec.policy()).unwrap();
    let changed = fixture.store.update(
        Some(&fixture.revision),
        |document| {
            document.care["spending"]["categories"]["stargod"] = json!(0);
            Ok(())
        },
    ).unwrap();
    assert_ne!(changed.revision.as_deref(), Some(fixture.revision.as_str()));
    assert!(std::ptr::eq(first, retained_document(original).unwrap()));
    assert_eq!(serde_json::to_vec(retained_document(original).unwrap()).unwrap(), bytes);
    assert_eq!(serde_json::to_vec(spec.policy()).unwrap(), policy);
    spec.check_result_custody().unwrap();
    assert!(original.recheck_current().is_err());
    assert!(spec.check_current().is_err());
    fixture.assert_no_ledger();
}

#[test]
fn stonedun26_retained_markers_keep_original_owner_and_refuse_equal_recapture() {
    let fixture = Fixture::explicit();
    let original = &fixture.admission.0.original;
    let sources = fixture.admission.source_markers_current().unwrap();
    let document = retained_document(original).unwrap();
    for _ in 0..8 {
        original.check_result_custody().unwrap();
        assert!(std::ptr::eq(document, retained_document(original).unwrap()));
        assert_eq!(retained_markers(original).unwrap().0, *sources.settings());
        assert_eq!(retained_markers(original).unwrap().1.as_ref(), sources.imported());
        sources.check_result_custody(&fixture.admission, &fixture.guard).unwrap();
    }
    let equal = Original::capture_at_load(
        &fixture.store, Some(&fixture.revision), Some(&fixture.source.canonicalize().unwrap()),
    ).unwrap();
    assert!(!equal.same(original));
    let bound = equal.bind(&fixture.guard, FIRST, "gjx", &first_role()).unwrap();
    assert_eq!(retained_markers(&equal).unwrap(), retained_markers(original).unwrap());
    assert!(sources.check_result_custody(&bound, &fixture.guard).is_err());
    let mut changed = sources;
    changed.settings.path = fixture.root.path().join("other-protected-owner");
    assert!(changed.check_result_custody(&fixture.admission, &fixture.guard).is_err());
    fixture.assert_no_ledger();
}

#[test]
fn stonedun26_expected_policy_is_retained_once_per_exact_bound_owner() {
    let fixture = Fixture::explicit();
    assert!(fixture.admission.0.expected_policy.get().is_none());
    let expected = retained_policy(&fixture.admission).unwrap();
    let raw = expected.raw.clone();
    let sha256 = expected.sha256.clone();
    for _ in 0..8 {
        assert!(std::ptr::eq(expected, retained_policy(&fixture.admission).unwrap()));
        fixture.admission.check_original_stargod_policy(&expected.policy, &sha256).unwrap();
    }
    let other = fixture.admission.0.original.bind(
        &fixture.guard, FIRST, "gjx", &first_role(),
    ).unwrap();
    assert!(!other.same(&fixture.admission));
    assert!(other.0.expected_policy.get().is_none());
    let independent = retained_policy(&other).unwrap();
    assert!(!std::ptr::eq(expected, independent));
    assert_eq!(independent.raw, raw);
    assert_eq!(independent.sha256, sha256);
    fixture.assert_no_ledger();
}

#[test]
fn stonedun26_failed_expected_policy_stays_error_without_blocking_free_source() {
    let mut missing = explicit_care();
    missing.as_object_mut().unwrap().remove("spending");
    for care in [None, Some(missing)] {
        let fixture = Fixture::new(care, original_options());
        let context = fixture.execution.stonedun_source_context(
            &fixture.admission, &fixture.guard,
        ).unwrap();
        assert!(fixture.admission.0.expected_policy.get().is_none());
        let first = retained_policy(&fixture.admission).err().unwrap();
        let entry = fixture.admission.0.expected_policy.get().unwrap();
        assert!(entry.is_err());
        for _ in 0..3 {
            assert_eq!(retained_policy(&fixture.admission).err().unwrap(), first);
            assert!(std::ptr::eq(entry, fixture.admission.0.expected_policy.get().unwrap()));
            context.check_current().unwrap();
            assert!(fixture.funding().is_err());
        }
        fixture.assert_no_ledger();
    }
}

#[test]
fn stonedun26_cached_policy_and_markers_do_not_authorize_changed_current_files() {
    let fixture = Fixture::explicit();
    let expected = retained_policy(&fixture.admission).unwrap();
    let sources = fixture.admission.source_markers_current().unwrap();
    let mut changed = expected.policy.clone();
    changed.reserve += 1;
    let changed_raw = serde_json::to_vec(&changed).unwrap();
    let changed_hash = format!("{:X}", Sha256::digest(&changed_raw));
    assert!(fixture.admission.check_original_stargod_policy(&changed, &changed_hash).is_err());
    assert!(fixture.admission.check_original_stargod_policy(
        &expected.policy, &"0".repeat(64),
    ).is_err());
    let path = fixture.source.join("unattended_settings.json");
    let mut bytes = fs::read(&path).unwrap();
    bytes.push(b' ');
    fs::write(&path, &bytes).unwrap();
    assert!(fixture.admission.recheck_current().is_err());
    assert!(sources.check_current(&fixture.admission, &fixture.guard).is_err());
    assert!(std::ptr::eq(expected, retained_policy(&fixture.admission).unwrap()));
    fixture.admission.check_original_stargod_policy(&expected.policy, &expected.sha256).unwrap();
    sources.check_result_custody(&fixture.admission, &fixture.guard).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    fixture.assert_no_ledger();
}

#[test]
fn stonedun30_source_and_funding_use_the_same_single_current_walk() {
    use crate::economic_callers::stonedun_origin06::SOURCE30_WALKS;
    let fixture = Fixture::explicit();
    let context = fixture.execution.stonedun_source_context(
        &fixture.admission, &fixture.guard,
    ).unwrap();
    let funding = fixture.funding().unwrap();
    SOURCE30_WALKS.with(|count| count.set(0));
    context.check_current().unwrap();
    assert_eq!(SOURCE30_WALKS.with(std::cell::Cell::get), 1);
    SOURCE30_WALKS.with(|count| count.set(0));
    funding.check_current().unwrap();
    assert_eq!(SOURCE30_WALKS.with(std::cell::Cell::get), 1);
    fixture.assert_no_ledger();
}

#[test]
fn stonedun30_source_and_funding_recheck_real_file_changes_after_original_custody() {
    use crate::economic_callers::stonedun_origin06::SOURCE30_CURRENT_HOOK;
    for paid in [false, true] {
        let fixture = Fixture::explicit();
        let context = fixture.execution.stonedun_source_context(
            &fixture.admission, &fixture.guard,
        ).unwrap();
        let funding = fixture.funding().unwrap();
        let path = fixture.source.join("task_params.json");
        let mut changed = fs::read(&path).unwrap();
        changed.push(b' ');
        let expected = changed.clone();
        let output = path.clone();
        let hit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let captured = hit.clone();
        SOURCE30_CURRENT_HOOK.with(|slot| {
            assert!(slot.borrow_mut().replace(Box::new(move || {
                fs::write(&output, changed).unwrap();
                captured.store(true, std::sync::atomic::Ordering::SeqCst);
            })).is_none());
        });
        let result = if paid { funding.check_current() } else { context.check_current() };
        assert!(result.is_err());
        assert!(hit.load(std::sync::atomic::Ordering::SeqCst));
        assert!(SOURCE30_CURRENT_HOOK.with(|slot| slot.borrow().is_none()));
        context.check_result_custody().unwrap();
        funding.check_result_custody().unwrap();
        assert_eq!(fs::read(&path).unwrap(), expected);
        fixture.assert_no_ledger();
    }
}
