use super::*;
use std::collections::HashMap;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportBinding {
    pub id: String,
    pub account: String,
    pub channel: Channel,
    pub legacy_role: Binding,
    pub current_role: Option<Binding>,
}

#[derive(Serialize)]
pub struct ImportReceipt {
    pub snapshot: Snapshot,
    pub added: usize,
    pub restored: usize,
}

// Only the typed, protected new rows and public role options survive the picker.
pub struct LegacyImport {
    store: PathBuf,
    revision: Option<String>,
    source: Option<(PathBuf, String)>,
    additions: Vec<Stored>,
    bindings: Vec<ImportBinding>,
    create_empty_store: bool,
}

impl LegacyImport {
    pub fn revision(&self) -> Option<&str> { self.revision.as_deref() }
    pub fn additions(&self) -> usize { self.additions.len() }
    pub fn bindings(&self) -> &[ImportBinding] { &self.bindings }
}

impl Store {
    #[cfg(windows)]
    pub(crate) fn import_legacy_first_workspace(
        &self, source: Option<(&Path, bool)>, config: Option<&Path>,
    ) -> Result<Snapshot, Error> {
        let Some((source, from_account_list)) = source else {
            return self.update(None, |_| Ok(()));
        };
        no_redirect(source)?;
        let raw = read_file(source)?.ok_or(Error::Missing)?;
        let value = crate::settings::strict_json_value(&raw).map_err(|_| Error::Invalid)?;
        let note = match (from_account_list, &value) {
            (true, Value::Object(_)) => Some("导入"),
            (false, Value::Array(_)) => None,
            _ => return Err(Error::Invalid),
        };
        let mut rows = legacy_value_objects(value, note)?;
        for row in &mut rows {
            let channel = row.get("channel");
            let bound = row.get("primary_role").is_some_and(|role| !role.is_null());
            // The old saved-role lookup used GJX when a bound account lacked a channel.
            if channel.and_then(Value::as_str) == Some("")
                || (bound && matches!(channel, None | Some(Value::Null)))
            {
                row.insert("channel".into(), Value::String(Channel::Gjx.id().into()));
            }
        }
        let default = if rows.iter().any(|row| matches!(row.get("channel"), None | Some(Value::Null))) {
            match config {
                Some(path) => {
                    let config = read_file(path)?.ok_or(Error::Changed)?;
                    let value = crate::settings::strict_json_value(&config).map_err(|_| Error::Invalid)?;
                    if !value.is_object() {
                        return Err(Error::Invalid);
                    }
                    // The old login used its configured channel only when none was supplied.
                    legacy_channel(value.get("channel"), Channel::Gjx).unwrap_or(Channel::Gjx)
                }
                None => Channel::Gjx,
            }
        } else {
            Channel::Gjx
        };
        let mut planned = self.plan_import(None, legacy_rows(rows, default)?, Some((source.to_owned(), digest(&raw))))?;
        // The first-attach journal must publish the selected roster even when it is empty.
        planned.create_empty_store = true;
        self.commit_legacy_import(planned, &[]).map(|receipt| receipt.snapshot)
    }

    pub fn prepare_legacy_import(
        &self, expected: Option<&str>, source: &Path, default_channel: Channel,
    ) -> Result<LegacyImport, Error> {
        no_redirect(source)?;
        let source = source.canonicalize().map_err(|_| Error::Missing)?;
        let raw = read_file(&source)?.ok_or(Error::Missing)?;
        let source_digest = digest(&raw);
        let filename = source.file_name().and_then(|name| name.to_str())
            .filter(|name| name.len() <= 2048 && !name.chars().any(char::is_control));
        let rows = legacy_rows(legacy_objects_with_map_note(&raw, filename)?, default_channel)?;
        self.plan_import(expected, rows, Some((source, source_digest)))
    }

    pub fn prepare_portable_legacy_import(
        &self, expected: Option<&str>, raw: &[u8], filename: &str, default_channel: Channel,
    ) -> Result<LegacyImport, Error> {
        if filename.is_empty()
            || filename.encode_utf16().count() > 255
            || filename.chars().any(|c| c.is_control() || matches!(c, '/' | '\\'))
        {
            return Err(Error::Invalid);
        }
        let rows = legacy_objects_with_map_note(raw, Some(filename))?;
        if rows.iter().any(|row| row.contains_key("password_protected")) {
            return Err(Error::LegacyProtected);
        }
        self.plan_import(expected, legacy_rows(rows, default_channel)?, None)
    }

    fn plan_import(
        &self, expected: Option<&str>, rows: Vec<Stored>, source: Option<(PathBuf, String)>,
    ) -> Result<LegacyImport, Error> {
        let current = self.snapshot()?;
        if current.revision.as_deref() != expected {
            return Err(Error::Changed);
        }
        let saved: HashMap<_, _> = current.accounts.iter()
            .map(|r| ((r.account.as_str(), r.channel.id()), r)).collect();
        let mut keys = HashSet::new();
        let mut additions = Vec::new();
        let mut bindings = Vec::new();
        for mut row in rows {
            if !keys.insert((row.account.clone(), row.channel.id())) {
                return Err(Error::Duplicate);
            }
            if let Some(existing) = saved.get(&(row.account.as_str(), row.channel.id())) {
                if let Some(legacy_role) = row.primary_role.take() {
                    if existing.primary_role.as_ref() != Some(&legacy_role) {
                        bindings.push(ImportBinding {
                            id: existing.id.clone(),
                            account: existing.account.clone(),
                            channel: existing.channel,
                            legacy_role,
                            current_role: existing.primary_role.clone(),
                        });
                    }
                }
            } else {
                additions.push(row);
            }
        }
        if current.accounts.len() + additions.len() > MAX_ACCOUNTS {
            return Err(Error::Invalid);
        }
        Ok(LegacyImport { store: self.path.clone(), revision: current.revision, source, additions, bindings, create_empty_store: false })
    }

    pub fn commit_legacy_import(
        &self, planned: LegacyImport, restore_ids: &[String],
    ) -> Result<ImportReceipt, Error> {
        let LegacyImport { store, revision, source, additions, bindings, create_empty_store } = planned;
        if store != self.path {
            return Err(Error::Changed);
        }
        let restorable: HashMap<_, _> = bindings.into_iter().filter(|r| r.current_role.is_none())
            .map(|r| (r.id.clone(), r)).collect();
        let selected: HashSet<_> = restore_ids.iter().map(String::as_str).collect();
        if selected.len() != restore_ids.len() || selected.len() > restorable.len()
            || selected.iter().any(|id| !restorable.contains_key(*id))
        {
            return Err(Error::ImportSelection);
        }
        let added = additions.len();
        let restored = selected.len();
        let snapshot = self.update_if_changed(revision.as_deref(), |document| {
            for row in &mut document.accounts {
                if selected.contains(row.id.as_str()) {
                    let original = &restorable[&row.id];
                    if row.primary_role.is_some() || row.account != original.account || row.channel != original.channel {
                        return Err(Error::Changed);
                    }
                    row.primary_role = Some(original.legacy_role.clone());
                }
            }
            document.accounts.extend(additions);
            if let Some((path, expected)) = source {
                if read_file(&path)?.as_ref().map(|raw| digest(raw)).as_deref() != Some(expected.as_str()) {
                    return Err(Error::Changed);
                }
            }
            Ok(create_empty_store || added != 0 || restored != 0)
        })?;
        Ok(ImportReceipt { snapshot, added, restored })
    }
}
