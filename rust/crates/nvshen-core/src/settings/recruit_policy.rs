//! Explicit policy provenance inside the existing protected settings document.
//! These immutable facts are not a spending reservation or native action permit.
use super::{care, digest, Document, Result};
use crate::spending::{Policy, CATEGORIES};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

const GLOBAL: &str = "global";
#[path="recruit_policy_history146.rs"]
mod historical146;
pub(crate) use historical146::validate_historical_paid;
pub(super) use historical146::original_selection_links;

fn invalid() -> String {
    "Original explicit recruit policy provenance changed".into()
}
fn identity(value: &str) -> Result<()> {
    if value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        Ok(())
    } else {
        Err(invalid())
    }
}
fn hash(value: &Value) -> Result<String> {
    Ok(digest(&serde_json::to_vec(value).map_err(|_| invalid())?))
}
pub(crate) fn digest_policy(policy: &Policy) -> Result<String> {
    hash(&serde_json::to_value(policy).map_err(|_| invalid())?)
}
fn archive_hash(document: &Document) -> Result<String> {
    Ok(digest(
        &serde_json::to_vec(&document.archive).map_err(|_| invalid())?,
    ))
}
fn profile<'a>(care: &'a Value, key: &str) -> Result<&'a Value> {
    if key == GLOBAL {
        Ok(care)
    } else {
        identity(key)?;
        care.get("roles")
            .and_then(|roles| roles.get(key))
            .ok_or_else(invalid)
    }
}
fn normalized_spending(raw: &Value) -> Result<Value> {
    let mut care = care::defaults();
    care["spending"] = raw.clone();
    Ok(care::validate(&care)?["spending"].clone())
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(
    tag = "presence",
    content = "value",
    rename_all = "camelCase",
    deny_unknown_fields
)]
enum Presence {
    Absent,
    Explicit(Value),
}

impl Presence {
    fn from_profile(value: &Value) -> Result<Self> {
        let profile = value.as_object().ok_or_else(invalid)?;
        Ok(match profile.get("spending") {
            Some(spending) => Self::Explicit(spending.clone()),
            None => Self::Absent,
        })
    }
    fn raw(&self) -> Option<&Value> {
        match self {
            Self::Absent => None,
            Self::Explicit(value) => Some(value),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Intent {
    raw: Presence,
    normalized_spending: Value,
    normalized_sha256: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Saved {
    schema: u8,
    archive_sha256: String,
    source: Option<PathBuf>,
    care: Value,
    intents: BTreeMap<String, Intent>,
    cleared_roles: BTreeSet<String>,
}

/// Captures the original GUI input before care normalization supplies defaults.
pub(super) struct SaveInput {
    key: String,
    raw: Presence,
}
impl SaveInput {
    pub(super) fn capture(scope: Option<&str>, original_input: &Value) -> Result<Self> {
        if let Some(scope) = scope {
            identity(scope)?;
        }
        Ok(Self {
            key: scope.unwrap_or(GLOBAL).into(),
            raw: Presence::from_profile(original_input)?,
        })
    }
}

/// Created only from a verified pre-edit document, consumed by one real save.
pub(super) struct Update {
    prior: Option<Saved>,
    archive: String,
    source: Option<PathBuf>,
}

pub(super) fn verify(document: &Document) -> Result<()> {
    let Some(saved) = &document.recruit_saved_care else {
        return Ok(());
    };
    if saved.schema != 1
        || saved.archive_sha256 != archive_hash(document)?
        || saved.source != document.legacy_source
        || saved.care != document.care
        || care::validate(&saved.care)? != saved.care
        || saved.intents.len() > 1001
        || saved.cleared_roles.len() > 1000
    {
        return Err(invalid());
    }
    for key in &saved.cleared_roles {
        identity(key)?;
        if document
            .care
            .get("roles")
            .and_then(|roles| roles.get(key))
            .is_some()
            || saved.intents.contains_key(key)
        {
            return Err(invalid());
        }
    }
    for (key, intent) in &saved.intents {
        if key != GLOBAL {
            identity(key)?;
        }
        let selected = profile(&document.care, key)?;
        let spending = selected.get("spending").ok_or_else(invalid)?;
        if spending != &intent.normalized_spending || hash(spending)? != intent.normalized_sha256 {
            return Err(invalid());
        }
        let expected = match &intent.raw {
            Presence::Absent => care::defaults()["spending"].clone(),
            Presence::Explicit(raw) => normalized_spending(raw)?,
        };
        if expected != *spending {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(super) fn prepare(document: &Document) -> Result<Update> {
    verify(document)?;
    Ok(Update {
        prior: document.recruit_saved_care.clone(),
        archive: archive_hash(document)?,
        source: document.legacy_source.clone(),
    })
}

pub(super) fn rebind_saved_source(document: &mut Document, source: PathBuf) {
    document.legacy_source = Some(source);
    if let Some(saved) = &mut document.recruit_saved_care {
        saved.source = document.legacy_source.clone();
    }
}

impl Update {
    fn next(self, document: &Document) -> Result<Saved> {
        if self.archive != archive_hash(document)? || self.source != document.legacy_source {
            return Err(invalid());
        }
        let mut saved = self.prior.unwrap_or(Saved {
            schema: 1,
            archive_sha256: self.archive,
            source: self.source,
            care: document.care.clone(),
            intents: BTreeMap::new(),
            cleared_roles: BTreeSet::new(),
        });
        saved.care = document.care.clone();
        Ok(saved)
    }
    pub(super) fn retain_intents(self, document: &mut Document) -> Result<()> {
        if self.prior.is_some() {
            document.recruit_saved_care = Some(self.next(document)?);
        }
        verify(document)
    }
    pub(super) fn record_save(self, document: &mut Document, input: SaveInput) -> Result<()> {
        let mut saved = self.next(document)?;
        let spending = profile(&document.care, &input.key)?
            .get("spending")
            .ok_or_else(invalid)?
            .clone();
        saved.cleared_roles.remove(&input.key);
        saved.intents.insert(
            input.key,
            Intent {
                raw: input.raw,
                normalized_sha256: hash(&spending)?,
                normalized_spending: spending,
            },
        );
        document.recruit_saved_care = Some(saved);
        verify(document)
    }
    pub(super) fn record_clear(self, document: &mut Document, role: &str) -> Result<()> {
        identity(role)?;
        if document
            .care
            .get("roles")
            .and_then(|roles| roles.get(role))
            .is_some()
        {
            return Err(invalid());
        }
        let mut saved = self.next(document)?;
        saved.intents.remove(role);
        saved.cleared_roles.insert(role.into());
        document.recruit_saved_care = Some(saved);
        verify(document)
    }
    pub(super) fn clear_for_import(self, document: &mut Document) -> Result<()> {
        if self.archive != archive_hash(document)? || self.source != document.legacy_source {
            return Err(invalid());
        }
        document.recruit_saved_care = None;
        Ok(())
    }
    pub(super) fn retain_same_source_import(
        self, document: &mut Document, previous: Option<&Value>, incoming: Option<&Value>,
    ) -> Result<()> {
        if self.source.is_none() || self.source != document.legacy_source {
            return Err(invalid());
        }
        if let Some(mut saved) = self.prior {
            fn spending<'a>(raw: Option<&'a Value>, key: &str) -> Option<&'a Value> {
                profile(raw?, key).ok()?.get("spending")
            }
            saved.intents.retain(|key, intent| {
                spending(previous, key) == spending(incoming, key)
                    && spending(Some(&document.care), key) == Some(&intent.normalized_spending)
            });
            saved.cleared_roles.retain(|key| profile(&document.care, key).is_err());
            saved.care = document.care.clone();
            saved.archive_sha256 = archive_hash(document)?;
            document.recruit_saved_care = Some(saved);
        }
        verify(document)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    Global,
    Role(String),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OriginKind {
    RawImport,
    ExplicitGuiSave,
}

struct Proof {
    owner: Arc<()>,
    policy: Policy,
    raw: Value,
    scope: Scope,
    kind: OriginKind,
    policy_sha256: String,
    archive_sha256: String,
    care_sha256: String,
    settings_path: PathBuf,
    settings_revision: Option<String>,
    imported_source: Option<PathBuf>,
}

/// Immutable original policy facts; construction remains private to capture.
#[derive(Clone)]
pub(crate) struct PolicyOrigin(Arc<Proof>);
impl PolicyOrigin {
    pub(crate) fn policy(&self) -> &Policy {
        &self.0.policy
    }
    pub(crate) fn raw_spending(&self) -> &Value {
        &self.0.raw
    }
    pub(crate) fn scope(&self) -> &Scope {
        &self.0.scope
    }
    pub(crate) fn kind(&self) -> OriginKind {
        self.0.kind
    }
    pub(crate) fn policy_sha256(&self) -> &str {
        &self.0.policy_sha256
    }
    pub(crate) fn settings_path(&self) -> &Path {
        &self.0.settings_path
    }
    pub(crate) fn settings_revision(&self) -> Option<&str> {
        self.0.settings_revision.as_deref()
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"kind":format!("{:?}",self.0.kind),"scope":match &self.0.scope {
            Scope::Global=>json!({"global":true}),Scope::Role(id)=>json!({"role":id})},
            "rawSpending":self.0.raw,"effectivePolicy":self.0.policy,"policySha256":self.0.policy_sha256,
            "settingsPath":self.0.settings_path,"settingsRevision":self.0.settings_revision,
            "archiveSha256":self.0.archive_sha256,"careSha256":self.0.care_sha256,
            "importedSource":self.0.imported_source,"grantsReservation":false,"grantsDraw":false})
    }
}

/// One immutable capture made during settings::recruit::Original load.
pub(super) struct Captured {
    owner: Arc<()>,
    global: Option<PolicyOrigin>,
    roles: BTreeMap<String, Option<PolicyOrigin>>,
}

/// Missing required explicit fields deny paid authority. Omitted unrelated
/// categories project only to zero, never the preference defaults.
fn explicit_policy(raw: &Value, current: &Value) -> Result<Option<Policy>> {
    let raw = raw.as_object().ok_or_else(invalid)?;
    if raw
        .keys()
        .any(|key| !matches!(key.as_str(), "day_limit" | "reserve" | "categories"))
    {
        return Err(invalid());
    }
    let number = |value: Option<&Value>| -> Result<Option<u64>> {
        value
            .map(|value| {
                value
                    .as_u64()
                    .filter(|value| *value <= 10_000_000)
                    .ok_or_else(invalid)
            })
            .transpose()
    };
    let day = number(raw.get("day_limit"))?;
    let reserve = number(raw.get("reserve"))?;
    let categories = raw
        .get("categories")
        .map(|value| value.as_object().ok_or_else(invalid))
        .transpose()?;
    if categories.is_some_and(|categories| {
        categories
            .keys()
            .any(|key| !CATEGORIES.contains(&key.as_str()))
    }) {
        return Err(invalid());
    }
    let mut values = CATEGORIES
        .iter()
        .map(|key| ((*key).to_owned(), 0))
        .collect::<BTreeMap<_, _>>();
    if let Some(categories) = categories {
        for (key, value) in categories {
            let value = number(Some(value))?.ok_or_else(invalid)?;
            if current
                .get("categories")
                .and_then(|row| row.get(key))
                .and_then(Value::as_u64)
                != Some(value)
            {
                return Ok(None);
            }
            values.insert(key.clone(), value);
        }
    }
    let Some(day_limit) = day else {
        return Ok(None);
    };
    let Some(reserve) = reserve else {
        return Ok(None);
    };
    if categories.and_then(|row| row.get("other")).is_none()
        || current.get("day_limit").and_then(Value::as_u64) != Some(day_limit)
        || current.get("reserve").and_then(Value::as_u64) != Some(reserve)
    {
        return Ok(None);
    }
    let policy = Policy {
        day_limit,
        reserve,
        categories: values,
    };
    policy.validate().map_err(|_| invalid())?;
    Ok(Some(policy))
}

impl Captured {
    pub(super) fn capture(
        document: &Document,
        path: &Path,
        revision: Option<&str>,
    ) -> Result<Self> {
        verify(document)?;
        if !path.is_absolute() {
            return Err(invalid());
        }
        let normalized = care::validate(&document.care)?;
        let owner = Arc::new(());
        let archive_sha256 = archive_hash(document)?;
        let care_sha256 = hash(&normalized)?;
        let raw_care = document.archive.get("unattended_settings.json").filter(|_| {
            document.stonedun_import.as_ref()
                .is_none_or(|proof| proof.config_was_present("unattended_settings.json"))
        });
        if let Some(raw_care) = raw_care {
            care::validate(raw_care)?;
        }
        let raw_roles = raw_care
            .and_then(|care| care.get("roles"))
            .and_then(Value::as_object);
        let current_roles = normalized
            .get("roles")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?;
        let saved = document.recruit_saved_care.as_ref();
        let create = |key: &str,
                      current: &Value,
                      raw: Option<&Value>,
                      kind: OriginKind|
         -> Result<Option<PolicyOrigin>> {
            let Some(raw) = raw else {
                return Ok(None);
            };
            let Some(policy) = explicit_policy(raw, current.get("spending").ok_or_else(invalid)?)?
            else {
                return Ok(None);
            };
            let policy_sha256 = digest_policy(&policy)?;
            Ok(Some(PolicyOrigin(Arc::new(Proof {
                owner: owner.clone(),
                policy,
                raw: raw.clone(),
                scope: if key == GLOBAL {
                    Scope::Global
                } else {
                    Scope::Role(key.into())
                },
                kind,
                policy_sha256,
                archive_sha256: archive_sha256.clone(),
                care_sha256: care_sha256.clone(),
                settings_path: path.into(),
                settings_revision: revision.map(str::to_owned),
                imported_source: document.legacy_source.clone(),
            }))))
        };
        let global_intent = saved.and_then(|saved| saved.intents.get(GLOBAL));
        let global = if let Some(intent) = global_intent {
            create(
                GLOBAL,
                &normalized,
                intent.raw.raw(),
                OriginKind::ExplicitGuiSave,
            )?
        } else {
            create(
                GLOBAL,
                &normalized,
                raw_care.and_then(|care| care.get("spending")),
                OriginKind::RawImport,
            )?
        };
        let mut roles = BTreeMap::new();
        let mut keys = current_roles.keys().cloned().collect::<BTreeSet<_>>();
        if let Some(raw_roles) = raw_roles {
            keys.extend(raw_roles.keys().cloned());
        }
        for key in keys {
            identity(&key)?;
            if let Some(current) = current_roles.get(&key) {
                let intent = saved.and_then(|saved| saved.intents.get(&key));
                let origin = if let Some(intent) = intent {
                    create(&key, current, intent.raw.raw(), OriginKind::ExplicitGuiSave)?
                } else {
                    create(
                        &key,
                        current,
                        raw_roles
                            .and_then(|roles| roles.get(&key))
                            .and_then(|role| role.get("spending")),
                        OriginKind::RawImport,
                    )?
                };
                roles.insert(key, origin);
            } else if !saved.is_some_and(|saved| saved.cleared_roles.contains(&key)) {
                //An old role disappearing without this explicit clear path cannot
                //silently activate a raw/global paid preference.
                roles.insert(key, None);
            }
        }
        Ok(Self {
            owner,
            global,
            roles,
        })
    }
    pub(super) fn select(&self, role: &str) -> Result<Option<PolicyOrigin>> {
        identity(role)?;
        Ok(self
            .roles
            .get(role)
            .cloned()
            .unwrap_or_else(|| self.global.clone()))
    }
    pub(super) fn owns(&self, role: &str, origin: &PolicyOrigin) -> Result<bool> {
        Ok(Arc::ptr_eq(&self.owner, &origin.0.owner)
            && self
                .select(role)?
                .is_some_and(|expected| expected.same(origin)))
    }
}

#[cfg(all(test, windows))]
#[path = "recruit_policy_tests.rs"]
mod tests;
