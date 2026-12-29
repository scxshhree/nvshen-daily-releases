use super::*;
use crate::{
    accounts::{AccountGuard, Binding, NewAccount},
    credentials,
    login::{gateway::Role, Channel},
    settings::{
        recruit::{Admission, Original},
        Store,
    },
};
use std::fs;

const ACCOUNT: &str = "recruit-policy-fixture";
const CHANNEL: &str = "gjx";

fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Policy Fixture".into(),
        level: 50,
    }
}

fn role_identity() -> String {
    crate::spending::identity(ACCOUNT, CHANNEL, role().rid, &role().server_id).unwrap()
}

fn care_with_other(other: u64) -> Value {
    let mut value = care::defaults();
    value["spending"]["day_limit"] = json!(4000);
    value["spending"]["reserve"] = json!(900);
    value["spending"]["categories"]["other"] = json!(other);
    value
}

fn without_spending() -> Value {
    let mut value = care::defaults();
    value.as_object_mut().unwrap().remove("spending");
    value
}

fn profile(value: &Value) -> Value {
    let mut value = value.clone();
    value.as_object_mut().unwrap().remove("roles");
    value
}

fn zero_care() -> Value {
    let mut value = care::defaults();
    value["spending"]["day_limit"] = json!(0);
    value["spending"]["reserve"] = json!(0);
    for category in CATEGORIES {
        value["spending"]["categories"][*category] = json!(0);
    }
    value
}

struct Fixture {
    root: tempfile::TempDir,
    source: Option<PathBuf>,
    store: Store,
    guard: AccountGuard,
}

impl Fixture {
    fn protected_only() -> Self {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let account_directory = root.path().join("account-library");
        fs::create_dir(&account_directory).unwrap();
        let accounts = crate::accounts::Store::new(account_directory.join("accounts.protected"));
        let mut new = NewAccount::temporary(
            ACCOUNT.into(),
            "synthetic-policy-fixture-password".into(),
            Channel::Gjx,
        );
        new.binding = Some(Binding::from(&role()));
        let snapshot = accounts.add(None, new).unwrap();
        let id = snapshot.accounts[0].id.clone();
        let guard = accounts
            .select_batch(snapshot.revision.as_deref(), std::slice::from_ref(&id))
            .unwrap()
            .guard_for(&id)
            .unwrap()
            .unwrap();
        Self {
            root,
            source: None,
            store,
            guard,
        }
    }

    fn imported(raw_care: Option<Value>) -> Self {
        let mut fixture = Self::protected_only();
        let source = fixture.root.path().join("legacy");
        fs::create_dir(&source).unwrap();
        fs::write(
            source.join("task_params.json"),
            br#"{"recruit":{"high_times":1,"allow_gold":true}}"#,
        )
        .unwrap();
        if let Some(raw_care) = raw_care {
            fs::write(
                source.join("unattended_settings.json"),
                serde_json::to_vec(&raw_care).unwrap(),
            )
            .unwrap();
        }
        fixture.store.import_folder(None, &source).unwrap();
        fixture.source = Some(source.canonicalize().unwrap());
        fixture
    }

    fn path(&self) -> &Path {
        &self.store.path
    }

    fn revision(&self) -> Option<String> {
        self.store.snapshot().unwrap().revision
    }

    fn original(&self) -> Result<Original> {
        let revision = self.store.snapshot()?.revision;
        Original::capture_at_load(&self.store, revision.as_deref(), self.source.as_deref())
    }

    fn original_from_current_bytes(&self) -> Result<Original> {
        let revision = fs::read(self.path()).ok().map(|raw| digest(&raw));
        Original::capture_at_load(&self.store, revision.as_deref(), self.source.as_deref())
    }

    fn bind(&self, original: &Original) -> Result<Admission> {
        original.bind(&self.guard, ACCOUNT, CHANNEL, &role())
    }

    fn admission(&self) -> Admission {
        self.bind(&self.original().unwrap()).unwrap()
    }

    fn origin(&self) -> Option<PolicyOrigin> {
        self.admission().original_policy_origin().unwrap()
    }

    fn save_care(&self, identity: Option<&str>, value: Value) {
        self.store
            .save_care(self.revision().as_deref(), identity, value)
            .unwrap();
    }

    fn plain(&self) -> Value {
        let protected = fs::read_to_string(self.path()).unwrap();
        serde_json::from_slice(&credentials::unprotect(&protected).unwrap()).unwrap()
    }

    // Deliberate document corruption is used only in rejection tests.
    fn corrupt(&self, change: impl FnOnce(&mut Value)) -> Vec<u8> {
        let mut plain = self.plain();
        change(&mut plain);
        let protected = credentials::protect(&serde_json::to_vec(&plain).unwrap()).unwrap();
        fs::write(self.path(), protected).unwrap();
        fs::read(self.path()).unwrap()
    }

    fn assert_current_corruption_rejected(&self, bytes: &[u8]) {
        assert!(self.store.snapshot().is_err());
        assert!(self.original_from_current_bytes().is_err());
        assert_eq!(fs::read(self.path()).unwrap(), bytes);
    }
}

fn assert_no_origin(fixture: &Fixture) {
    let admission = fixture.admission();
    assert!(admission.original_policy_origin().unwrap().is_none());
    admission.recheck_current().unwrap();
    admission.check_result_custody().unwrap();
}

fn assert_policy(origin: &PolicyOrigin, day: u64, reserve: u64, other: u64) {
    assert_eq!(origin.policy().day_limit, day);
    assert_eq!(origin.policy().reserve, reserve);
    assert_eq!(origin.policy().categories.len(), CATEGORIES.len());
    assert_eq!(origin.policy().categories["other"], other);
    origin.policy().validate().unwrap();
    assert_eq!(
        origin.policy_sha256(),
        hash(&serde_json::to_value(origin.policy()).unwrap()).unwrap()
    );
}

#[test]
fn recruit_policy107_no_care_and_allow_gold_are_not_explicit_policy() {
    let fixture = Fixture::imported(None);
    let admission = fixture.admission();
    assert_eq!(admission.options().normalized_values()["allow_gold"], true);
    assert_eq!(
        admission.captured_policy_preference().unwrap().day_limit,
        3000
    );
    assert!(admission.original_policy_origin().unwrap().is_none());
    assert!(fixture.plain().get("recruitSavedCare").is_none());
}

#[test]
fn recruit_policy107_missing_global_spending_does_not_use_normalized_defaults() {
    let fixture = Fixture::imported(Some(without_spending()));
    assert_no_origin(&fixture);
    assert!(
        fixture
            .admission()
            .captured_policy_preference()
            .unwrap()
            .categories["quickbattle"]
            > 0
    );
    assert!(fixture.plain()["archive"]["unattended_settings.json"]
        .get("spending")
        .is_none());
}

#[test]
fn recruit_policy107_existing_role_without_spending_never_inherits_global() {
    let mut raw = care_with_other(660);
    raw["roles"][role_identity()] = profile(&without_spending());
    let fixture = Fixture::imported(Some(raw));
    assert_no_origin(&fixture);
    assert_eq!(
        fixture
            .admission()
            .captured_policy_preference()
            .unwrap()
            .categories["other"],
        0
    );
}

#[test]
fn recruit_policy107_explicit_zero_is_a_real_zero_policy() {
    let fixture = Fixture::imported(Some(zero_care()));
    let origin = fixture.origin().unwrap();
    assert_eq!(origin.kind(), OriginKind::RawImport);
    assert_eq!(origin.scope(), &Scope::Global);
    assert_policy(&origin, 0, 0, 0);
    assert!(origin.policy().categories.values().all(|value| *value == 0));
    assert_eq!(origin.raw_spending(), &zero_care()["spending"]);
}

#[test]
fn recruit_policy107_raw_import_retains_exact_policy_and_non_permit_evidence() {
    let raw = care_with_other(880);
    let fixture = Fixture::imported(Some(raw.clone()));
    let admission = fixture.admission();
    let origin = admission.original_policy_origin().unwrap().unwrap();
    assert_policy(&origin, 4000, 900, 880);
    assert_eq!(origin.raw_spending(), &raw["spending"]);
    assert_eq!(origin.kind(), OriginKind::RawImport);
    assert_eq!(origin.scope(), &Scope::Global);
    assert_eq!(origin.settings_path(), fixture.path());
    assert_eq!(origin.settings_revision(), fixture.revision().as_deref());
    let evidence = origin.evidence();
    assert_eq!(evidence["grantsReservation"], false);
    assert_eq!(evidence["grantsDraw"], false);
    assert_eq!(evidence["rawSpending"], raw["spending"]);
    assert_eq!(evidence["importedSource"], json!(fixture.source));
    assert_eq!(
        evidence["archiveSha256"],
        hash(&fixture.plain()["archive"]).unwrap()
    );
    assert_eq!(
        evidence["careSha256"],
        hash(&fixture.store.snapshot().unwrap().care).unwrap()
    );
    admission.recheck_policy_origin(&origin).unwrap();
}

#[test]
fn recruit_policy107_omitted_legacy_categories_project_zero_without_claiming_presence() {
    let mut raw = care_with_other(440);
    raw["spending"]["categories"]
        .as_object_mut()
        .unwrap()
        .remove("stargod");
    raw["spending"]["categories"]
        .as_object_mut()
        .unwrap()
        .remove("quickbattle");
    let fixture = Fixture::imported(Some(raw.clone()));
    let origin = fixture.origin().unwrap();
    assert_policy(&origin, 4000, 900, 440);
    for category in ["stargod", "quickbattle"] {
        assert_eq!(origin.policy().categories[category], 0);
        assert!(origin.raw_spending()["categories"].get(category).is_none());
        assert!(
            fixture
                .admission()
                .captured_policy_preference()
                .unwrap()
                .categories[category]
                > 0
        );
    }
    assert_eq!(origin.raw_spending(), &raw["spending"]);
}

#[test]
fn recruit_policy107_old_schema_absence_remains_absence_after_normalization() {
    let mut raw = without_spending();
    for key in ["roles", "monitor", "exploration", "goldtouch"] {
        raw.as_object_mut().unwrap().remove(key);
    }
    for key in ["idle_enabled", "unlimited"] {
        raw["dispatch"].as_object_mut().unwrap().remove(key);
    }
    for key in ["retry_min", "max_retries"] {
        raw["daily"].as_object_mut().unwrap().remove(key);
    }
    for key in ["sort_by", "players_first", "optimize_team"] {
        raw["gem"].as_object_mut().unwrap().remove(key);
    }
    let fixture = Fixture::imported(Some(raw.clone()));
    assert_no_origin(&fixture);
    assert!(fixture
        .store
        .snapshot()
        .unwrap()
        .care
        .get("spending")
        .is_some());
    assert_eq!(fixture.plain()["archive"]["unattended_settings.json"], raw);
    assert!(fixture.plain().get("recruitSavedCare").is_none());
}

#[test]
fn recruit_policy107_incomplete_or_unknown_policy_is_rejected_by_actual_save() {
    let fixture = Fixture::imported(None);
    let original = fs::read(fixture.path()).unwrap();
    for pointer in ["day_limit", "reserve", "other"] {
        let mut input = care_with_other(220);
        if pointer == "other" {
            input["spending"]["categories"]
                .as_object_mut()
                .unwrap()
                .remove(pointer);
        } else {
            input["spending"].as_object_mut().unwrap().remove(pointer);
        }
        assert!(fixture
            .store
            .save_care(fixture.revision().as_deref(), None, input)
            .is_err());
        assert_eq!(fs::read(fixture.path()).unwrap(), original);
    }
    let mut unknown = care_with_other(220);
    unknown["spending"]["categories"]["future"] = json!(1);
    assert!(fixture
        .store
        .save_care(fixture.revision().as_deref(), None, unknown)
        .is_err());
    let mut invalid_type = care_with_other(220);
    invalid_type["spending"]["categories"]["other"] = json!("220");
    assert!(fixture
        .store
        .save_care(fixture.revision().as_deref(), None, invalid_type)
        .is_err());
    assert_eq!(fs::read(fixture.path()).unwrap(), original);
    assert_no_origin(&fixture);
}

#[test]
fn recruit_policy107_actual_global_gui_save_supersedes_missing_import_policy() {
    let fixture = Fixture::imported(Some(without_spending()));
    let archive = fixture.plain()["archive"].clone();
    assert_no_origin(&fixture);
    let input = care_with_other(1320);
    fixture.save_care(None, input.clone());
    let origin = fixture.origin().unwrap();
    assert_eq!(origin.kind(), OriginKind::ExplicitGuiSave);
    assert_eq!(origin.scope(), &Scope::Global);
    assert_policy(&origin, 4000, 900, 1320);
    assert_eq!(origin.raw_spending(), &input["spending"]);
    assert_eq!(fixture.plain()["archive"], archive);
    assert!(fixture.plain()["archive"]["unattended_settings.json"]
        .get("spending")
        .is_none());
}

#[test]
fn recruit_policy107_actual_gui_save_preserves_omitted_category_presence_and_zero_projection() {
    let fixture = Fixture::imported(Some(without_spending()));
    let mut input = care_with_other(1100);
    for category in ["stargod", "quickbattle"] {
        input["spending"]["categories"]
            .as_object_mut()
            .unwrap()
            .remove(category);
    }
    fixture.save_care(None, input.clone());
    let origin = fixture.origin().unwrap();
    assert_eq!(origin.kind(), OriginKind::ExplicitGuiSave);
    assert_eq!(origin.raw_spending(), &input["spending"]);
    assert_policy(&origin, 4000, 900, 1100);
    for category in ["stargod", "quickbattle"] {
        assert_eq!(origin.policy().categories[category], 0);
        assert!(origin.raw_spending()["categories"].get(category).is_none());
        assert!(
            fixture.store.snapshot().unwrap().care["spending"]["categories"][category]
                .as_u64()
                .unwrap()
                > 0
        );
    }
}

#[test]
fn recruit_policy107_actual_role_gui_save_repairs_missing_role_policy() {
    let mut raw = care_with_other(1100);
    raw["roles"][role_identity()] = profile(&without_spending());
    let fixture = Fixture::imported(Some(raw));
    assert_no_origin(&fixture);
    let input = care_with_other(1540);
    fixture.save_care(Some(&role_identity()), input.clone());
    let origin = fixture.origin().unwrap();
    assert_eq!(origin.kind(), OriginKind::ExplicitGuiSave);
    assert_eq!(origin.scope(), &Scope::Role(role_identity()));
    assert_policy(&origin, 4000, 900, 1540);
    assert_eq!(origin.raw_spending(), &input["spending"]);
    assert!(
        fixture.plain()["archive"]["unattended_settings.json"]["roles"][role_identity()]
            .get("spending")
            .is_none()
    );
}

#[test]
fn recruit_policy107_global_gui_save_cannot_grant_existing_missing_role_policy() {
    let mut raw = without_spending();
    raw["roles"][role_identity()] = profile(&without_spending());
    let fixture = Fixture::imported(Some(raw));
    let role_before = fixture.store.snapshot().unwrap().care["roles"][role_identity()].clone();
    fixture.save_care(None, care_with_other(1980));
    assert_no_origin(&fixture);
    assert_eq!(
        fixture.store.snapshot().unwrap().care["roles"][role_identity()],
        role_before
    );
    assert!(fixture.plain()["recruitSavedCare"]["intents"]
        .get("global")
        .is_some());
    assert!(fixture.plain()["recruitSavedCare"]["intents"]
        .get(role_identity())
        .is_none());
}

#[test]
fn recruit_policy107_global_gui_save_preserves_explicit_zero_role_policy() {
    let mut raw = care_with_other(880);
    raw["roles"][role_identity()] = profile(&zero_care());
    let fixture = Fixture::imported(Some(raw));
    let role_before = fixture.store.snapshot().unwrap().care["roles"][role_identity()].clone();
    fixture.save_care(None, care_with_other(2200));
    let origin = fixture.origin().unwrap();
    assert_eq!(origin.kind(), OriginKind::RawImport);
    assert_eq!(origin.scope(), &Scope::Role(role_identity()));
    assert_policy(&origin, 0, 0, 0);
    assert_eq!(
        fixture.store.snapshot().unwrap().care["roles"][role_identity()],
        role_before
    );
}

#[test]
fn recruit_policy107_actual_clear_profile_records_removal_and_allows_global_fallback() {
    let mut raw = care_with_other(880);
    raw["roles"][role_identity()] = profile(&without_spending());
    let fixture = Fixture::imported(Some(raw));
    fixture.save_care(Some(&role_identity()), care_with_other(220));
    fixture.save_care(None, care_with_other(1760));
    assert_eq!(
        fixture.origin().unwrap().scope(),
        &Scope::Role(role_identity())
    );
    fixture
        .store
        .clear_profile(fixture.revision().as_deref(), &role_identity())
        .unwrap();
    let origin = fixture.origin().unwrap();
    assert_eq!(origin.scope(), &Scope::Global);
    assert_eq!(origin.kind(), OriginKind::ExplicitGuiSave);
    assert_policy(&origin, 4000, 900, 1760);
    let plain = fixture.plain();
    assert!(plain["care"]["roles"].get(role_identity()).is_none());
    assert!(plain["recruitSavedCare"]["intents"]
        .get(role_identity())
        .is_none());
    assert_eq!(
        plain["recruitSavedCare"]["clearedRoles"],
        json!([role_identity()])
    );
}

#[test]
fn recruit_policy107_new_import_clears_gui_intent_without_relabeling_history() {
    let mut fixture = Fixture::imported(Some(without_spending()));
    fixture.save_care(None, care_with_other(1980));
    let old_admission = fixture.admission();
    let old_origin = old_admission.original_policy_origin().unwrap().unwrap();
    let new_source = fixture.root.path().join("next-legacy");
    fs::create_dir(&new_source).unwrap();
    fs::write(new_source.join("task_params.json"), b"{}").unwrap();
    fs::write(
        new_source.join("unattended_settings.json"),
        serde_json::to_vec(&without_spending()).unwrap(),
    )
    .unwrap();
    fixture
        .store
        .import_folder(fixture.revision().as_deref(), &new_source)
        .unwrap();
    fixture.source = Some(new_source.canonicalize().unwrap());
    assert!(fixture.plain().get("recruitSavedCare").is_none());
    assert_no_origin(&fixture);
    assert_policy(&old_origin, 4000, 900, 1980);
    old_admission.check_result_custody().unwrap();
    assert!(old_admission.recheck_policy_origin(&old_origin).is_err());
}

#[test]
fn recruit_policy107_old_origin_is_historical_after_edit_and_new_work_refuses() {
    let fixture = Fixture::imported(Some(care_with_other(660)));
    let original = fixture.original().unwrap();
    let admission = fixture.bind(&original).unwrap();
    let origin = admission.original_policy_origin().unwrap().unwrap();
    let old_evidence = origin.evidence();
    fixture.save_care(None, care_with_other(1760));
    admission.check_result_custody().unwrap();
    assert!(admission.recheck_current().is_err());
    assert!(admission.recheck_policy_origin(&origin).is_err());
    let historical = admission.original_policy_origin().unwrap().unwrap();
    assert!(origin.same(&historical));
    assert_eq!(historical.evidence(), old_evidence);
    assert_policy(&historical, 4000, 900, 660);
    let current = fixture.origin().unwrap();
    assert!(!origin.same(&current));
    assert_policy(&current, 4000, 900, 1760);
}

#[test]
fn recruit_policy107_clones_and_selections_share_capture_but_new_original_is_foreign() {
    let fixture = Fixture::imported(Some(care_with_other(880)));
    let original = fixture.original().unwrap();
    let admission = fixture.bind(&original).unwrap();
    let origin = admission.original_policy_origin().unwrap().unwrap();
    let same_capture = fixture
        .bind(&original)
        .unwrap()
        .original_policy_origin()
        .unwrap()
        .unwrap();
    assert!(origin.same(&origin.clone()));
    assert!(origin.same(&same_capture));
    admission.clone().recheck_policy_origin(&origin).unwrap();
    let other_original = fixture.original().unwrap();
    let foreign_admission = fixture.bind(&other_original).unwrap();
    let foreign = foreign_admission.original_policy_origin().unwrap().unwrap();
    assert!(!original.same(&other_original));
    assert!(!origin.same(&foreign));
    assert_eq!(origin.evidence(), foreign.evidence());
    assert!(admission.recheck_policy_origin(&foreign).is_err());
    assert!(foreign_admission.recheck_policy_origin(&origin).is_err());
    admission.recheck_policy_origin(&origin).unwrap();
}

#[test]
fn recruit_policy107_protected_only_actual_save_has_explicit_gui_origin() {
    let fixture = Fixture::protected_only();
    assert_no_origin(&fixture);
    fixture.save_care(None, care_with_other(1100));
    let origin = fixture.origin().unwrap();
    assert_eq!(origin.kind(), OriginKind::ExplicitGuiSave);
    assert_eq!(origin.scope(), &Scope::Global);
    assert_policy(&origin, 4000, 900, 1100);
    assert!(fixture.plain()["archive"].as_object().unwrap().is_empty());
    assert_eq!(origin.evidence()["importedSource"], Value::Null);
    assert!(fixture.plain()["recruitSavedCare"]["source"].is_null());
}

#[test]
fn recruit_policy107_unrelated_task_and_workspace_saves_do_not_create_policy_intent() {
    let fixture = Fixture::imported(Some(without_spending()));
    fixture
        .store
        .save_task(
            fixture.revision().as_deref(),
            "recruit",
            json!({"allow_gold":true,"high_times":3}),
        )
        .unwrap();
    assert!(fixture.plain().get("recruitSavedCare").is_none());
    fixture
        .store
        .save_task(
            fixture.revision().as_deref(),
            "dispatch",
            json!({"stop_on_coin":false}),
        )
        .unwrap();
    let snapshot = fixture.store.snapshot().unwrap();
    fixture
        .store
        .save_workspace(
            snapshot.revision.as_deref(),
            snapshot.workspace,
            snapshot.selected,
        )
        .unwrap();
    assert!(fixture.plain().get("recruitSavedCare").is_none());
    assert_no_origin(&fixture);
    fixture.save_care(None, care_with_other(660));
    let saved_record = fixture.plain()["recruitSavedCare"].clone();
    fixture
        .store
        .save_task(
            fixture.revision().as_deref(),
            "recruit",
            json!({"normal_times":0}),
        )
        .unwrap();
    assert_eq!(fixture.plain()["recruitSavedCare"], saved_record);
    assert_eq!(
        fixture.origin().unwrap().kind(),
        OriginKind::ExplicitGuiSave
    );
}

#[test]
fn recruit_policy107_gui_save_without_raw_spending_supersedes_old_permission_with_absence() {
    let fixture = Fixture::imported(Some(care_with_other(880)));
    assert!(fixture.origin().is_some());
    fixture.save_care(None, without_spending());
    assert_no_origin(&fixture);
    assert_eq!(
        fixture.plain()["recruitSavedCare"]["intents"]["global"]["raw"]["presence"],
        "absent"
    );
    assert_eq!(
        fixture
            .admission()
            .captured_policy_preference()
            .unwrap()
            .day_limit,
        3000
    );
}

#[test]
fn recruit_policy107_saved_raw_normalized_and_hash_tampering_are_rejected() {
    for variant in 0..4 {
        let fixture = Fixture::imported(Some(without_spending()));
        fixture.save_care(None, care_with_other(660));
        let corrupted = fixture.corrupt(|plain| {
            let intent = &mut plain["recruitSavedCare"]["intents"]["global"];
            match variant {
                0 => intent["raw"]["value"]["categories"]["other"] = json!(880),
                1 => intent["normalizedSpending"]["categories"]["other"] = json!(880),
                2 => intent["normalizedSha256"] = json!("0".repeat(64)),
                _ => intent["raw"]["presence"] = json!("unknown"),
            }
        });
        fixture.assert_current_corruption_rejected(&corrupted);
    }
}

#[test]
fn recruit_policy107_current_care_and_saved_care_must_match() {
    for saved_side in [false, true] {
        let fixture = Fixture::imported(Some(without_spending()));
        fixture.save_care(None, care_with_other(660));
        let corrupted = fixture.corrupt(|plain| {
            if saved_side {
                plain["recruitSavedCare"]["care"]["spending"]["categories"]["other"] = json!(880);
            } else {
                plain["care"]["spending"]["categories"]["other"] = json!(880);
            }
        });
        fixture.assert_current_corruption_rejected(&corrupted);
    }
}

#[test]
fn recruit_policy107_archive_hash_and_saved_source_tampering_are_rejected() {
    for variant in 0..3 {
        let fixture = Fixture::imported(Some(without_spending()));
        fixture.save_care(None, care_with_other(660));
        let wrong_source = fixture.root.path().join("wrong-source");
        let corrupted = fixture.corrupt(|plain| match variant {
            0 => plain["archive"]["task_params.json"]["recruit"]["high_times"] = json!(2),
            1 => plain["recruitSavedCare"]["archiveSha256"] = json!("0".repeat(64)),
            _ => plain["recruitSavedCare"]["source"] = json!(wrong_source),
        });
        fixture.assert_current_corruption_rejected(&corrupted);
    }
}

#[test]
fn recruit_policy107_unknown_saved_fields_and_false_role_removal_are_rejected() {
    for variant in 0..3 {
        let fixture = Fixture::imported(Some(without_spending()));
        fixture.save_care(Some(&role_identity()), care_with_other(660));
        let corrupted = fixture.corrupt(|plain| match variant {
            0 => plain["recruitSavedCare"]["unknown"] = json!(true),
            1 => plain["recruitSavedCare"]["clearedRoles"] = json!([role_identity()]),
            _ => plain["recruitSavedCare"]["schema"] = json!(2),
        });
        fixture.assert_current_corruption_rejected(&corrupted);
    }
}

#[test]
fn recruit_policy107_malformed_and_duplicate_protected_originals_are_rejected() {
    for duplicate in [false, true] {
        let fixture = Fixture::imported(Some(care_with_other(880)));
        let raw = if duplicate {
            let mut original = serde_json::to_string(&fixture.plain()).unwrap();
            original.pop();
            original.push_str(",\"care\":{}}");
            original
        } else {
            "{\"schema\":1,".into()
        };
        let protected = credentials::protect(raw.as_bytes()).unwrap();
        fs::write(fixture.path(), protected).unwrap();
        let corrupted = fs::read(fixture.path()).unwrap();
        assert!(fixture.original_from_current_bytes().is_err());
        assert_eq!(fs::read(fixture.path()).unwrap(), corrupted);
    }
}

#[test]
fn recruit_policy107_wrong_source_or_changed_archive_cannot_recapture_policy() {
    let fixture = Fixture::imported(Some(care_with_other(880)));
    let original = fixture.original().unwrap();
    let admission = fixture.bind(&original).unwrap();
    let origin = admission.original_policy_origin().unwrap().unwrap();
    let wrong = fixture.root.path().join("wrong-legacy");
    fs::create_dir(&wrong).unwrap();
    assert!(Original::capture_at_load(
        &fixture.store,
        fixture.revision().as_deref(),
        Some(&wrong.canonicalize().unwrap())
    )
    .is_err());
    assert!(
        Original::capture_at_load(&fixture.store, fixture.revision().as_deref(), None).is_err()
    );
    let source_path = fixture
        .source
        .as_ref()
        .unwrap()
        .join("unattended_settings.json");
    fs::write(
        &source_path,
        serde_json::to_vec(&care_with_other(1760)).unwrap(),
    )
    .unwrap();
    let edited = fs::read(&source_path).unwrap();
    assert!(fixture.original().is_err());
    assert!(admission.recheck_policy_origin(&origin).is_err());
    admission.check_result_custody().unwrap();
    let historical = admission.original_policy_origin().unwrap().unwrap();
    assert!(origin.same(&historical));
    assert_policy(&historical, 4000, 900, 880);
    assert_eq!(fs::read(&source_path).unwrap(), edited);
}
