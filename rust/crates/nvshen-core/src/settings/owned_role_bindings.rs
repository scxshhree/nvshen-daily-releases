use super::{source_files, PathBuf, Result, Store, Value, MAX_BYTES};
use serde_json::json;
use std::sync::{Arc, OnceLock};

pub(crate) type Capture = Result<Arc<Bindings>>;

pub(crate) struct Bindings {
    path: PathBuf,
    file: Option<source_files::SourceFile>,
    primary: Vec<crate::accounts::Binding>,
    cached: OnceLock<Result<Option<Value>>>,
}

impl Bindings {
    pub(crate) fn capture(store: &Store) -> Capture {
        let path = std::path::absolute(&store.path)
            .map_err(|_| "原生角色绑定目录不可用")?
            .with_file_name("accounts-v1.json");
        let file = source_files::SourceFile::capture(&path, MAX_BYTES as u64)?;
        let primary = file.as_ref().map(|file| crate::accounts::primary_bindings(file.raw()))
            .transpose().map_err(|e| e.to_string())?.unwrap_or_default();
        let captured = Arc::new(Self { path, file, primary, cached: OnceLock::new() });
        captured.current()?;
        Ok(captured)
    }

    pub(super) fn primary(&self) -> &[crate::accounts::Binding] {
        &self.primary
    }

    pub(super) fn current(&self) -> Result<()> {
        source_files::recheck_file(&self.path, self.file.as_ref())
            .map_err(|_| "原生角色绑定已变化，请重新读取后再执行".into())
    }

    fn merge(&self, legacy: Option<Value>, cached: Option<&Value>) -> Result<Option<Value>> {
        if self.primary.is_empty() && cached.is_none() {
            return Ok(legacy);
        }
        let rows = match legacy {
            None => Vec::new(),
            Some(Value::Array(rows)) => rows,
            Some(mut document) => document.get_mut("accounts").and_then(|rows| rows.as_array_mut())
                .map(std::mem::take).ok_or("原有角色名单格式无效")?,
        };
        let primary = self.primary.iter().map(|role|
            json!({"primary_role":{"rid":role.rid,"srv_id":role.server_id,"name":role.name}})
        );
        Ok(Some(Value::Array(rows.into_iter().chain(primary).chain(cached.cloned()).collect())))
    }

    pub(super) fn with_legacy(&self, legacy: Option<Value>) -> Result<Option<Value>> {
        self.merge(legacy, None)
    }

    pub(super) fn with_gemrealm_roles(&self, legacy: Option<Value>) -> Result<Option<Value>> {
        // Only gem ownership historically includes non-primary cached roles.
        let cached = self.cached.get_or_init(|| {
            let Some(file) = &self.file else { return Ok(None); };
            let roles = crate::accounts::cached_bindings(file.raw()).map_err(|err| err.to_string())?;
            Ok((!roles.is_empty()).then(|| json!({"roles": roles.into_iter().map(|role|
                json!({"rid":role.rid,"srv_id":role.server_id,"name":role.name})
            ).collect::<Vec<_>>()})))
        });
        self.merge(legacy, cached.as_ref().map_err(Clone::clone)?.as_ref())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::accounts::{Binding, NewAccount, Store as AccountStore};
    use crate::login::Channel;

    fn account(name: &str, server_id: Option<&str>) -> NewAccount {
        let mut account =
            NewAccount::temporary(name.into(), "fixture-password".into(), Channel::H365);
        account.binding = server_id.map(|server_id| Binding {
            rid: 42,
            server_id: server_id.into(),
            name: format!("Role {server_id}"),
        });
        account
    }

    #[test]
    fn owned_role_bindings_merge_only_role_identity_from_saved_accounts() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings-v1.protected"));
        let accounts = AccountStore::new(root.path().join("accounts-v1.json"));
        let first = accounts.add(None, account("native-one", Some("ns_300"))).unwrap();
        let mut disabled = account("native-two", Some("ns_301"));
        disabled.enabled = false;
        let second = accounts.add(first.revision.as_deref(), disabled).unwrap();
        accounts.add(second.revision.as_deref(), account("unbound", None)).unwrap();

        let captured = Bindings::capture(&store).unwrap();
        let native = json!([
            {"primary_role":{"rid":42,"srv_id":"ns_300","name":"Role ns_300"}},
            {"primary_role":{"rid":42,"srv_id":"ns_301","name":"Role ns_301"}}
        ]);
        let native_rows = captured.with_legacy(None).unwrap().unwrap();
        let mut actual = native_rows.as_array().unwrap().clone();
        actual.sort_by_key(|row| row["primary_role"]["srv_id"].as_str().unwrap().to_owned());
        assert_eq!(Value::Array(actual), native);

        let legacy_row = json!({"primary_role":{"rid":7,"srv_id":"ns_302","name":"Legacy Role"}});
        let mut expected = native_rows.as_array().unwrap().clone();
        expected.insert(0, legacy_row.clone());
        assert_eq!(
            captured.with_legacy(Some(json!({"accounts":[legacy_row.clone()]}))).unwrap(),
            Some(Value::Array(expected.clone()))
        );
        assert_eq!(
            captured.with_legacy(Some(json!([legacy_row]))).unwrap(),
            Some(Value::Array(expected))
        );
        assert!(captured.with_legacy(Some(json!({"accounts":false}))).is_err());
    }

    #[test]
    fn owned_role_bindings_recheck_refuses_store_creation_and_account_changes() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings-v1.protected"));
        let accounts = AccountStore::new(root.path().join("accounts-v1.json"));
        let absent = Bindings::capture(&store).unwrap();
        assert_eq!(absent.with_legacy(None).unwrap(), None);
        let legacy = json!({"accounts":[]});
        assert_eq!(absent.with_legacy(Some(legacy.clone())).unwrap(), Some(legacy));
        absent.current().unwrap();

        let saved = accounts.add(None, account("native-one", Some("ns_300"))).unwrap();
        assert!(absent.current().is_err());
        let captured = Bindings::capture(&store).unwrap();
        captured.current().unwrap();
        accounts.add(saved.revision.as_deref(), account("native-two", Some("ns_301"))).unwrap();
        assert!(captured.current().is_err());
    }

    #[test]
    fn owned_role_bindings_reach_each_gameplay_rule_without_legacy_accounts() {
        use crate::settings::{arena_team, crossladder, elitematch, gemrealm};

        let root = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings-v1.protected"));
        let accounts = AccountStore::new(root.path().join("accounts-v1.json"));
        let old_accounts = source.path().join("accounts_saved.json");
        std::fs::write(
            &old_accounts,
            br#"[{"account":"fixture","password":"fixture-password","channel":"h365",
                "primary_role":{"rid":42,"srv_id":"ns_300","name":"Primary"},
                "roles":[{"rid":55,"srv_id":"ns_302","name":"Secondary","lev":12}]}]"#,
        ).unwrap();
        accounts.import_legacy(None, &old_accounts).unwrap();
        std::fs::write(source.path().join("task_params.json"), b"{}").unwrap();
        std::fs::write(source.path().join("unattended.lock"), [0u8]).unwrap();
        std::fs::write(
            source.path().join("whitelist.json"),
            br#"{"names":["Explicit Block"],"name_keywords":[],"auto_from_roles":false}"#,
        ).unwrap();
        store.import_folder(None, source.path()).unwrap();
        let password = "fixture-migration-password";
        let mut package = Vec::new();
        crate::migration::export(root.path(), password, |sealed| {
            package.extend_from_slice(sealed);
            Ok(())
        }).unwrap();
        let destination = tempfile::tempdir().unwrap();
        crate::migration::import(destination.path(), &package, password).unwrap();
        let active = crate::migration::generation::folder(destination.path()).unwrap();
        let store = Store::new(active.join("settings-v1.protected"));
        let settings = store.snapshot().unwrap();
        let legacy = store.legacy_source().unwrap();
        assert!(!legacy.as_ref().unwrap().join("accounts_saved.json").exists());
        let bindings = Bindings::capture(&store).unwrap();
        let revision = settings.revision.as_deref();
        let source = legacy.as_deref();
        let ladder = crossladder::Original::capture(&store, revision, source, bindings.clone())
            .unwrap();
        let team = arena_team::Original::capture(&store, revision, source, bindings.clone())
            .unwrap();
        let elite = elitematch::Original::capture(&store, revision, source, bindings.clone())
            .unwrap();
        let gem = gemrealm::Original::capture(&store, revision, source, bindings).unwrap();

        let own = json!({"rid":42,"srv_id":"ns_300","name":"Renamed"});
        let other_server = json!({"rid":42,"srv_id":"ns_301","name":"Other Server"});
        let elite_own = json!({"rid":42,"srv_id":"ns_300","name":"Explicit Block"});
        let elite_other = json!({"rid":42,"srv_id":"ns_301","name":"Explicit Block"});
        let secondary = json!({"rid":55,"srv_id":"ns_302","name":"Secondary"});
        let stranger = json!({"rid":77,"srv_id":"ns_302","name":"Stranger"});
        assert!(!ladder.allowed(&own).unwrap());
        assert!(ladder.allowed(&other_server).unwrap());
        assert!(ladder.allowed(&secondary).unwrap());
        assert!(!team.allowed(&own).unwrap());
        assert!(team.allowed(&other_server).unwrap());
        assert!(team.allowed(&secondary).unwrap());
        assert!(elite.allowed(&elite_own).unwrap());
        assert!(!elite.allowed(&elite_other).unwrap());
        assert!(!gem.allowed(&own).unwrap());
        assert!(!gem.allowed(&secondary).unwrap());
        assert!(gem.allowed(&stranger).unwrap());
    }
}
