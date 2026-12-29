//! Display-only role caches stored in the sealed account archive.
use super::*;
use zeroize::Zeroize;

const MAX_ROLES: usize = 1024;
const LOOKUP_FIELD: &str = "$nvshenRoleLookup";

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum State {
    Missing,
    Cached,
    Invalid,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all(serialize = "camelCase"))]
struct CachedRole {
    rid: u32,
    name: String,
    #[serde(rename(deserialize = "srv_id"))]
    server_id: String,
    #[serde(default, rename(deserialize = "lev"))]
    level: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleCache {
    revision: Option<String>,
    id: String,
    state: State,
    roles: Vec<CachedRole>,
}

#[derive(Deserialize)]
struct Archive<'a> {
    #[serde(borrow)]
    account: std::borrow::Cow<'a, str>,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default, deserialize_with = "present_roles")]
    roles: Option<Vec<CachedRole>>,
}

#[derive(Deserialize)]
struct LookupArchive<'a> {
    #[serde(borrow, rename = "$nvshenRoleLookup")]
    lookup: LookupCache<'a>,
}

#[derive(Deserialize)]
struct LookupCache<'a> {
    #[serde(borrow)]
    account: std::borrow::Cow<'a, str>,
    channel: Channel,
    roles: Vec<CachedRole>,
}

fn present_roles<'de, D>(deserializer: D) -> Result<Option<Vec<CachedRole>>, D::Error>
where D: serde::Deserializer<'de> {
    Vec::deserialize(deserializer).map(Some)
}

fn valid_roles<'a>(mut roles: impl ExactSizeIterator<Item = (u32, &'a str, &'a str)>) -> bool {
    let mut seen = HashSet::new();
    roles.len() <= MAX_ROLES && roles.all(|(rid, server, name)| {
        rid != 0 && !name.trim().is_empty() && name.len() <= 512
            && !name.chars().any(char::is_control)
            && crate::login::directory::valid_server_id(server)
            && seen.insert((rid, server))
    })
}

fn project_roles(roles: Vec<CachedRole>) -> (State, Vec<CachedRole>) {
    if valid_roles(roles.iter().map(|role| (role.rid, role.server_id.as_str(), role.name.as_str()))) {
        (State::Cached, roles)
    } else {
        (State::Invalid, Vec::new())
    }
}

fn project(row: &Stored) -> (State, Vec<CachedRole>) {
    let Some(sealed) = &row.extra_protected else { return (State::Missing, Vec::new()) };
    let Ok(raw) = credentials::unprotect(sealed) else { return (State::Invalid, Vec::new()) };
    if let Ok(archive) = serde_json::from_slice::<LookupArchive<'_>>(&raw) {
        let lookup = archive.lookup;
        return if lookup.account == row.account && lookup.channel == row.channel && !lookup.roles.is_empty() {
            project_roles(lookup.roles)
        } else {
            (State::Invalid, Vec::new())
        };
    }
    let Ok(archive) = serde_json::from_slice::<Archive<'_>>(&raw) else {
        return (State::Invalid, Vec::new());
    };
    let Some(roles) = archive.roles else { return (State::Missing, Vec::new()) };
    // A previous build may have edited the account identity while retaining its
    // original archive. An implicit old channel cannot prove that ownership.
    let channel = archive.channel.filter(|channel| !channel.is_empty()).map(Value::String);
    if archive.account != row.account || channel.is_none()
        || legacy_channel(channel.as_ref(), row.channel) != Ok(row.channel)
    {
        return (State::Invalid, Vec::new());
    }
    project_roles(roles)
}

pub(crate) fn cached_bindings(raw: &[u8]) -> Result<Vec<Binding>, Error> {
    Ok(document(Some(raw))?.accounts.iter().flat_map(|account| project(account).1)
        .map(|role| Binding { rid: role.rid, server_id: role.server_id, name: role.name })
        .collect())
}

fn wipe_strings(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(items) => items.iter_mut().for_each(wipe_strings),
        Value::Object(fields) => fields.values_mut().for_each(wipe_strings),
        _ => {}
    }
}

fn seal_lookup(row: &Stored, roles: &[Role]) -> Result<String, Error> {
    let mut archive = match &row.extra_protected {
        Some(sealed) => {
            let original = credentials::unprotect(sealed).map_err(|_| Error::Credential)?;
            crate::settings::strict_config_object(&original).map_err(|_| Error::Invalid)?
        }
        None => serde_json::json!({ "account": row.account, "channel": row.channel }),
    };
    let lookup = roles.iter().map(|role| serde_json::json!({
        "rid": role.rid, "srv_id": role.server_id, "name": role.name, "lev": role.level,
    })).collect::<Vec<_>>();
    archive.as_object_mut().ok_or(Error::Invalid)?.insert(LOOKUP_FIELD.into(), serde_json::json!({
        "account": row.account, "channel": row.channel, "roles": lookup,
    }));
    let encoded = serde_json::to_vec(&archive).map(Zeroizing::new);
    // Older protected archives may contain credentials needed by the diagnostics redactor.
    wipe_strings(&mut archive);
    credentials::protect(&encoded.map_err(|_| Error::Invalid)?).map_err(|_| Error::Credential)
}

impl Store {
    pub(crate) fn select_role_lookup(
        &self, expected: Option<&str>, ids: &[String],
    ) -> Result<BatchSelection, Error> {
        BatchSelection::select_for_role_lookup(self, expected, ids)
    }

    pub(crate) fn commit_role_lookup(
        &self, expected: Option<&str>, updates: &[(String, Vec<Role>)],
    ) -> Result<Snapshot, Error> {
        if updates.is_empty() {
            let snapshot = self.snapshot()?;
            return if snapshot.revision.as_deref() == expected { Ok(snapshot) } else { Err(Error::Changed) };
        }
        if updates.len() > MAX_ACCOUNTS {
            return Err(Error::Invalid);
        }
        self.update(expected, |document| {
            let mut seen = HashSet::new();
            for (id, roles) in updates {
                if !seen.insert(id) || roles.is_empty()
                    || !valid_roles(roles.iter().map(|role| (role.rid, role.server_id.as_str(), role.name.as_str())))
                {
                    return Err(Error::Invalid);
                }
                let row = document.accounts.iter_mut().find(|row| row.id == *id).ok_or(Error::Missing)?;
                if !row.enabled || !row.has_password || row.primary_role.as_ref().is_some_and(|binding| {
                    !roles.iter().any(|role| {
                        role.rid == binding.rid && role.server_id == binding.server_id && role.name == binding.name
                    })
                }) {
                    return Err(Error::Invalid);
                }
                row.extra_protected = Some(seal_lookup(row, roles)?);
            }
            Ok(())
        })
    }

    pub fn saved_role_cache(&self, expected: Option<&str>, id: &str) -> Result<RoleCache, Error> {
        let raw = read_file(&self.path)?;
        let revision = raw.as_deref().map(|bytes| digest(bytes));
        if revision.as_deref() != expected {
            return Err(Error::Changed);
        }
        let account = document(raw.as_deref().map(Vec::as_slice))?.accounts.into_iter()
            .find(|row| row.id == id).ok_or(Error::Missing)?;
        let (state, roles) = project(&account);
        if read_file(&self.path)?.as_deref().map(|bytes| digest(bytes)) != revision {
            return Err(Error::Changed);
        }
        Ok(RoleCache { revision, id: account.id, state, roles })
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn role128_import_and_reseal_project_only_the_original_roles_for_the_current_identity() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original.json");
        let fixture = std::env::var_os("NVSHEN_ROLE128_REFERENCE").map(PathBuf::from);
        let bytes = fixture.map(|path| fs::read(path).unwrap()).unwrap_or_else(|| serde_json::to_vec(&json!([
            {"account":"fixture","password":"temporary-test-secret","channel":"p18","roles":[
                {"rid":7,"srv_id":"ns_301","name":"First","lev":0,"avatar":"private-extra"},
                {"rid":7,"srv_id":"ns_302","name":"Second","lev":25,"job":1},
                {"rid":8,"srv_id":"ns_303","name":"Third"}],
                "primary_role":{"rid":7,"srv_id":"ns_302","name":"Second"}}
        ])).unwrap());
        fs::write(&original, &bytes).unwrap();
        let store = Store::new(directory.path().join("accounts-v1.json"));
        let imported = store.import_legacy(None, &original).unwrap();
        let row = &imported.accounts[0];
        let native = fs::read(&store.path).unwrap();
        let cache = store.saved_role_cache(imported.revision.as_deref(), &row.id).unwrap();
        assert_eq!(cache.state, State::Cached);
        let exposed = serde_json::to_value(cache).unwrap();
        assert_eq!(exposed["roles"], json!([
            {"rid":7,"serverId":"ns_301","name":"First","level":0},
            {"rid":7,"serverId":"ns_302","name":"Second","level":25},
            {"rid":8,"serverId":"ns_303","name":"Third","level":null}
        ]));
        assert_eq!(fs::read(&store.path).unwrap(), native);
        assert_eq!(fs::read(&original).unwrap(), bytes);
        assert!(matches!(store.saved_role_cache(None, &row.id), Err(Error::Changed)));
        assert!(matches!(store.saved_role_cache(imported.revision.as_deref(), "other"), Err(Error::Missing)));

        let mut vault = crate::migration::SecretVault::default();
        migration::capture(&native, &mut vault).unwrap();
        let transported = migration::restore(&native, &vault).unwrap();
        let restored = Store::new(directory.path().join("transferred.json"));
        fs::write(&restored.path, &*transported).unwrap();
        let review = restored.snapshot().unwrap();
        assert_eq!(review.accounts[0].primary_role, row.primary_role);
        let checked = restored.saved_role_cache(review.revision.as_deref(), &row.id).unwrap();
        assert_eq!(serde_json::to_value(checked).unwrap()["roles"], exposed["roles"]);

        let edited = store.edit(imported.revision.as_deref(), &row.id, EditAccount {
            account: row.account.clone(), channel: Channel::H365, note: String::new(),
            enabled: true, password: Some(Zeroizing::new("test-replacement".into())), clear_binding: false,
        }).unwrap();
        assert_eq!(store.saved_role_cache(edited.revision.as_deref(), &row.id).unwrap().state, State::Invalid);
        assert!(edited.accounts[0].primary_role.is_none());
    }

    #[test]
    fn role128_empty_missing_malformed_and_mismatched_are_not_interchangeable() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("original.json");
        fs::write(&source, serde_json::to_vec(&json!([
            {"account":"empty","password":"fake-secret","channel":"gjx","roles":[]},
            {"account":"missing","password":"fake-secret","channel":"gjx"},
            {"account":"malformed","password":"fake-secret","channel":"gjx","roles":null},
            {"account":"unidentified","password":"fake-secret","roles":[]},
            {"account":"duplicate","password":"fake-secret","channel":"gjx","roles":[
                {"rid":1,"srv_id":"ns_301","name":"One"},{"rid":1,"srv_id":"ns_301","name":"Two"}]}
        ])).unwrap()).unwrap();
        let store = Store::new(directory.path().join("accounts-v1.json"));
        let snapshot = store.import_legacy(None, &source).unwrap();
        for (row, expected) in snapshot.accounts.iter().zip([State::Cached, State::Missing, State::Invalid, State::Invalid, State::Invalid]) {
            let result = store.saved_role_cache(snapshot.revision.as_deref(), &row.id).unwrap();
            assert_eq!(result.state, expected, "{}", row.account);
            assert!(result.roles.is_empty());
        }
    }

    fn fetched(rid: u32, name: &str, level: u16) -> Role {
        Role { rid, server_id: "ns_301".into(), name: name.into(), level }
    }

    #[test]
    fn role129_commits_only_successful_caches_without_replacing_the_legacy_archive_or_binding() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("original.json");
        let imported = json!([
            {"account":"bound","password":"temporary-password-a","channel":"p18","note":"bound note",
                "primary_role":{"rid":1,"srv_id":"ns_301","name":"Main"},
                "roles":[{"rid":1,"srv_id":"ns_301","name":"Main","lev":3,"avatar":"retained"}],
                "unknown":{"nested":["retained",null,10]}},
            {"account":"failed","password":"temporary-password-b","channel":"h365",
                "roles":[{"rid":2,"srv_id":"ns_301","name":"Old","lev":4}]}
        ]);
        let old_bytes = serde_json::to_vec(&imported).unwrap();
        fs::write(&source, &old_bytes).unwrap();
        let store = Store::new(directory.path().join("accounts-v1.json"));
        let initial = store.import_legacy(None, &source).unwrap();
        let initial = store.add(initial.revision.as_deref(), NewAccount::temporary(
            "native".into(), "temporary-password-c".into(), Channel::Gjx,
        )).unwrap();
        let expected = initial.revision.as_deref();
        let ids: Vec<_> = initial.accounts.iter().map(|row| row.id.clone()).collect();
        let selected = store.select_role_lookup(expected, &ids).unwrap();
        assert_eq!(selected.iter().map(|(row, _)| row.id.as_str()).collect::<Vec<_>>(),
            ids.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(selected[0].1.binding.is_some());
        assert!(selected[1..].iter().all(|(_, login)| login.binding.is_none()));
        assert!(store.batch_login(expected, &ids).is_err());

        let before = fs::read(&store.path).unwrap();
        let before_doc = document(Some(&before)).unwrap();
        let updated = store.commit_role_lookup(expected, &[
            (ids[0].clone(), vec![fetched(1, "Main", 20), fetched(3, "Alt", 22)]),
            (ids[2].clone(), vec![fetched(4, "New", 13)]),
        ]).unwrap();
        assert_eq!(updated.accounts, initial.accounts);
        assert_ne!(updated.revision, initial.revision);
        assert_eq!(selected.recheck().unwrap_err(), Error::Changed);
        assert_eq!(fs::read(&source).unwrap(), old_bytes);
        let after = fs::read(&store.path).unwrap();
        let after_doc = document(Some(&after)).unwrap();
        for (old, new) in before_doc.accounts.iter().zip(&after_doc.accounts) {
            assert_eq!(old.password_protected, new.password_protected);
        }
        assert_eq!(before_doc.accounts[1].extra_protected, after_doc.accounts[1].extra_protected);
        let mut archive: Value = serde_json::from_slice(&credentials::unprotect(
            after_doc.accounts[0].extra_protected.as_ref().unwrap(),
        ).unwrap()).unwrap();
        archive.as_object_mut().unwrap().remove(LOOKUP_FIELD).unwrap();
        assert_eq!(archive, imported[0]);
        assert_eq!(serde_json::to_value(store.saved_role_cache(updated.revision.as_deref(), &ids[0]).unwrap()).unwrap()["roles"], json!([
            {"rid":1,"serverId":"ns_301","name":"Main","level":20},
            {"rid":3,"serverId":"ns_301","name":"Alt","level":22},
        ]));
        assert_eq!(store.saved_role_cache(updated.revision.as_deref(), &ids[1]).unwrap().roles[0].level, Some(4));
        assert_eq!(store.saved_role_cache(updated.revision.as_deref(), &ids[2]).unwrap().roles[0].level, Some(13));
        assert!(matches!(store.commit_role_lookup(expected, &[]), Err(Error::Changed)));
        assert_eq!(fs::read(&store.path).unwrap(), after);

        let mut vault = crate::migration::SecretVault::default();
        migration::capture(&after, &mut vault).unwrap();
        let restored = Store::new(directory.path().join("restored.json"));
        fs::write(&restored.path, &*migration::restore(&after, &vault).unwrap()).unwrap();
        let restored_snapshot = restored.snapshot().unwrap();
        assert_eq!(restored_snapshot.accounts, initial.accounts);
        assert_eq!(restored.saved_role_cache(restored_snapshot.revision.as_deref(), &ids[2]).unwrap().roles[0].level, Some(13));
    }

    #[test]
    fn role129_rejects_mismatched_binding_and_invalid_selection_without_a_partial_commit() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("original.json");
        fs::write(&source, serde_json::to_vec(&json!([
            {"account":"same","password":"temporary-password-a","channel":"gjx"},
            {"account":"same","password":"temporary-password-b","channel":"h365",
                "primary_role":{"rid":1,"srv_id":"ns_301","name":"Main"}},
            {"account":"disabled","password":"temporary-password-c","channel":"gjx","enabled":false}
        ])).unwrap()).unwrap();
        let store = Store::new(directory.path().join("accounts-v1.json"));
        let snapshot = store.import_legacy(None, &source).unwrap();
        let same = &snapshot.accounts[0].id;
        let bound = &snapshot.accounts[1].id;
        let disabled = &snapshot.accounts[2].id;
        let rev = snapshot.revision.as_deref();
        assert!(matches!(store.select_role_lookup(rev, &[same.clone(), bound.clone()]), Err(Error::Invalid)));
        assert!(matches!(store.select_role_lookup(rev, &[same.clone(), disabled.clone()]), Err(Error::Invalid)));
        assert!(matches!(store.select_role_lookup(rev, &[same.clone(), same.clone()]), Err(Error::Invalid)));
        assert!(matches!(store.select_role_lookup(None, &[same.clone()]), Err(Error::Changed)));

        let before = fs::read(&store.path).unwrap();
        for impossible in [vec![], vec![fetched(1, "OldName", 1)], vec![fetched(1, "Main", 1), fetched(1, "Main", 2)]] {
            assert!(matches!(store.commit_role_lookup(rev, &[
                (same.clone(), vec![fetched(2, "Other", 3)]),
                (bound.clone(), impossible),
            ]), Err(Error::Invalid)));
            assert_eq!(fs::read(&store.path).unwrap(), before);
        }
        assert_eq!(store.commit_role_lookup(rev, &[]).unwrap().revision, snapshot.revision);
        assert_eq!(fs::read(&store.path).unwrap(), before);
    }
}
