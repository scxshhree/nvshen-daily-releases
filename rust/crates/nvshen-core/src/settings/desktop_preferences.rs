//! Desktop preferences live in the same protected revision; unknown fields stay raw.
use super::*;
pub(super) const LEGACY_UPDATE_SETTINGS: &str = "app_update_settings.json";

pub(super) fn legacy_update_enabled(raw: &[u8]) -> Result<bool> {
    let raw = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw);
    let invalid = || "旧更新设置格式无效，原设置保留".to_owned();
    let value = source_files::object(raw).map_err(|_| invalid())?;
    let row = value.as_object().ok_or_else(invalid)?;
    if row.len() != 2 || !row.get("source").is_some_and(Value::is_string) {
        return Err(invalid());
    }
    row.get("enabled").and_then(Value::as_bool).ok_or_else(invalid)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDownloadPreference {
    pub revision: Option<String>,
    pub optional_auto_download: bool,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Options {
    pub close_to_tray: bool,
    pub prevent_sleep: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            prevent_sleep: false,
        }
    }
}
pub(super) fn defaults() -> Value {
    json!({"schema":1,"close_to_tray":true,"prevent_sleep":false})
}
pub(super) fn parse(raw: &Value) -> Result<Options> {
    let row = raw.as_object().ok_or("桌面常驻设置须为对象，原设置保留")?;
    if row.get("schema").and_then(Value::as_u64) != Some(1) {
        return Err("桌面常驻设置版本无效，原设置保留".into());
    }
    let flag = |name| {
        row.get(name)
            .and_then(Value::as_bool)
            .ok_or_else(|| "桌面常驻开关须为布尔值，原设置保留".to_owned())
    };
    Ok(Options {
        close_to_tray: flag("close_to_tray")?,
        prevent_sleep: flag("prevent_sleep")?,
    })
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub revision: Option<String>,
    pub options: Options,
}
impl Store {
    pub fn update_download_preference(&self) -> Result<UpdateDownloadPreference> {
        let raw = read(&self.path)?;
        let revision = raw.as_ref().map(|bytes| digest(bytes));
        let document = decode(raw.as_deref().map(Vec::as_slice))?;
        if read(&self.path)?.as_ref().map(|bytes| digest(bytes)) != revision {
            return Err(storage_error());
        }
        Ok(UpdateDownloadPreference {
            revision,
            optional_auto_download: document.optional_update_download.unwrap_or(false),
        })
    }

    pub fn save_update_download_preference(&self, revision: Option<&str>, enabled: bool)
        -> Result<UpdateDownloadPreference>
    {
        let result = self.update_if_changed(revision, |document| {
            if document.optional_update_download == Some(enabled) {
                return Ok(false);
            }
            document.optional_update_download = Some(enabled);
            Ok(true)
        }, || Ok(()))?;
        Ok(UpdateDownloadPreference { revision: result.revision, optional_auto_download: enabled })
    }

    pub fn desktop_preferences(&self) -> Result<Snapshot> {
        let raw = read(&self.path)?;
        let revision = raw.as_ref().map(|bytes| digest(bytes));
        let document = decode(raw.as_deref().map(Vec::as_slice))?;
        let options = parse(&document.desktop)?;
        if read(&self.path)?.as_ref().map(|bytes| digest(bytes)) != revision {
            return Err(storage_error());
        }
        Ok(Snapshot { revision, options })
    }
    pub fn save_desktop_preferences(
        &self,
        revision: Option<&str>,
        options: Options,
    ) -> Result<Snapshot> {
        let saved = self.update(revision, |document| {
            parse(&document.desktop)?;
            let row = document.desktop.as_object_mut().ok_or_else(storage_error)?;
            row.insert("close_to_tray".into(), json!(options.close_to_tray));
            row.insert("prevent_sleep".into(), json!(options.prevent_sleep));
            Ok(())
        })?;
        let current = self.desktop_preferences()?;
        if current.revision != saved.revision {
            return Err("桌面设置保存后版本已变化，请重新读取".into());
        }
        Ok(current)
    }
}
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn update_download_preference_imports_boolean_without_rebinding_or_importing_source() {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("original");
        let incoming = root.path().join("updater-only");
        fs::create_dir(&original).unwrap();
        fs::create_dir(&incoming).unwrap();
        fs::write(original.join("gui_state.json"), br#"{"checked":["sign"]}"#).unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        assert!(!store.update_download_preference().unwrap().optional_auto_download);
        let first = store.import_folder(None, &original).unwrap();
        let prior_source = store.legacy_source().unwrap();
        let ledger = original.join("diamond_spending.sqlite3");
        fs::write(&ledger, b"retained ledger").unwrap();
        let raw = br#"{"enabled":true,"source":"retained-fixture-custom-source"}"#;
        let update = incoming.join(LEGACY_UPDATE_SETTINGS);
        fs::write(&update, raw).unwrap();
        let imported = store.import_folder(first.revision.as_deref(), &incoming).unwrap();
        assert_eq!(imported.selected, first.selected);
        assert_eq!(store.legacy_source().unwrap(), prior_source);
        assert!(store.update_download_preference().unwrap().optional_auto_download);
        let document = decode(read(&store.path).unwrap().as_deref().map(Vec::as_slice)).unwrap();
        assert!(!serde_json::to_string(&document).unwrap().contains("retained-fixture-custom-source"));
        let saved = store.save_update_download_preference(imported.revision.as_deref(), false).unwrap();
        assert!(!store.update_download_preference().unwrap().optional_auto_download);
        assert!(store.save_update_download_preference(imported.revision.as_deref(), true).is_err());
        let repeated = store.save_update_download_preference(saved.revision.as_deref(), false).unwrap();
        assert_eq!(repeated.revision, saved.revision);
        assert_eq!(fs::read(&update).unwrap(), raw);
        assert_eq!(fs::read(&ledger).unwrap(), b"retained ledger");
        fs::write(&update, br#"{"enabled":1,"source":""}"#).unwrap();
        assert!(store.import_folder(saved.revision.as_deref(), &incoming).is_err());
        assert_eq!(store.update_download_preference().unwrap().revision, saved.revision);
    }
    #[test]
    fn desktop_preferences_absent_read_is_in_memory_and_does_not_create_files() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let view = store.desktop_preferences().unwrap();
        assert!(view.revision.is_none());
        assert_eq!(view.options, Options::default());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    }
    #[test]
    fn desktop_preferences_import_preserves_false_unknown_values_and_original_bytes() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("legacy");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"), b"{}").unwrap();
        let raw=br#"{"schema":1,"close_to_tray":false,"prevent_sleep":true,"future":{"zero":0,"empty":[],"flag":false}}"#;
        fs::write(source.join("desktop_settings.json"), raw).unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let saved = store.import_folder(None, &source).unwrap();
        assert_eq!(
            store.desktop_preferences().unwrap().options,
            Options {
                close_to_tray: false,
                prevent_sleep: true
            }
        );
        let value = store
            .save_desktop_preferences(
                saved.revision.as_deref(),
                Options {
                    close_to_tray: true,
                    prevent_sleep: false,
                },
            )
            .unwrap();
        assert!(store
            .save_desktop_preferences(saved.revision.as_deref(), Options::default())
            .is_err());
        let doc = decode(read(&store.path).unwrap().as_deref().map(Vec::as_slice)).unwrap();
        assert_eq!(
            doc.desktop["future"],
            json!({"zero":0,"empty":[],"flag":false})
        );
        assert_eq!(fs::read(source.join("desktop_settings.json")).unwrap(), raw);
        assert_eq!(
            store.desktop_preferences().unwrap().revision,
            value.revision
        );
        assert!(!source.join("diamond_spending.sqlite3").exists());
    }
    #[test]
    fn desktop_only_directory_preserves_the_bound_ledger_and_task_settings() {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join("legacy");
        let preferences = root.path().join("preferences");
        fs::create_dir(&legacy).unwrap();
        fs::create_dir(&preferences).unwrap();
        fs::write(legacy.join("gui_state.json"), br#"{"checked":["sign"]}"#).unwrap();
        let original_desktop =
            br#"{"schema":1,"close_to_tray":true,"prevent_sleep":false,"kept":[0,false]}"#;
        fs::write(legacy.join("desktop_settings.json"), original_desktop).unwrap();
        let desktop_only =
            br#"{"schema":1,"close_to_tray":false,"prevent_sleep":true,"added":false}"#;
        fs::write(preferences.join("desktop_settings.json"), desktop_only).unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let previous = store.import_folder(None, &legacy).unwrap();
        let bound = store.legacy_source().unwrap();
        let ledger = legacy.join("diamond_spending.sqlite3");
        fs::write(&ledger, b"unmodified legacy ledger").unwrap();
        let saved = store.import_folder(previous.revision.as_deref(), &preferences).unwrap();
        assert_eq!(saved.selected, previous.selected);
        assert_eq!(store.legacy_source().unwrap(), bound);
        assert_eq!(store.desktop_preferences().unwrap().options,
            Options { close_to_tray: false, prevent_sleep: true });
        let doc = decode(read(&store.path).unwrap().as_deref().map(Vec::as_slice)).unwrap();
        assert_eq!(doc.desktop["kept"], json!([0, false]));
        assert_eq!(doc.desktop["added"], json!(false));
        assert_eq!(doc.archive["desktop_settings.json"], serde_json::from_slice::<Value>(original_desktop).unwrap());
        assert_eq!(fs::read(&ledger).unwrap(), b"unmodified legacy ledger");
        assert_eq!(fs::read(preferences.join("desktop_settings.json")).unwrap(), desktop_only);
        assert!(store.import_folder(previous.revision.as_deref(), &preferences).is_err());
        assert_eq!(store.snapshot().unwrap().revision, saved.revision);

        let fresh = Store::new(root.path().join("fresh.protected"));
        assert!(fresh.import_folder(None, &preferences).is_ok());
        assert_eq!(fresh.legacy_source().unwrap(), None);
    }
    #[test]
    fn desktop_preferences_invalid_import_never_replaces_current_settings() {
        for value in [
            json!({"schema":1,"close_to_tray":0,"prevent_sleep":false}),
            json!({"schema":2,"close_to_tray":false,"prevent_sleep":false}),
            json!({"schema":1,"close_to_tray":false}),
        ] {
            let root = tempfile::tempdir().unwrap();
            let source = root.path().join("legacy");
            fs::create_dir(&source).unwrap();
            fs::write(source.join("task_params.json"), b"{}").unwrap();
            fs::write(
                source.join("desktop_settings.json"),
                serde_json::to_vec(&value).unwrap(),
            )
            .unwrap();
            let store = Store::new(root.path().join("settings.protected"));
            assert!(store.import_folder(None, &source).is_err());
            assert!(!store.path.exists());
        }
    }
}
