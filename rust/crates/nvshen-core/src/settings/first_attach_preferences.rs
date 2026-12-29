use super::*;

#[cfg(windows)]
pub(super) struct Preferences {
    desktop: Option<desktop::Options>,
    optional_update_download: Option<bool>,
}

#[cfg(windows)]
impl Preferences {
    fn from_document(document: &Document) -> Result<Self> {
        let options = desktop::parse(&document.desktop)?;
        Ok(Self {
            desktop: (options != desktop::Options::default()).then_some(options),
            optional_update_download: document.optional_update_download,
        })
    }

    pub(super) fn apply(&self, document: &mut Document) -> Result<()> {
        if let Some(options) = self.desktop {
            let target = document.desktop.as_object_mut().ok_or_else(storage_error)?;
            target.insert("close_to_tray".into(), json!(options.close_to_tray));
            target.insert("prevent_sleep".into(), json!(options.prevent_sleep));
        }
        if let Some(enabled) = self.optional_update_download {
            document.optional_update_download = Some(enabled);
        }
        Ok(())
    }
}

pub(super) fn eligible(document: &Document) -> bool {
    let Some(desktop_settings) = document.desktop.as_object() else { return false; };
    if desktop::parse(&document.desktop).is_err()
        || desktop_settings.iter().any(|(key, value)| match key.as_str() {
            "schema" | "close_to_tray" | "prevent_sleep" => false,
            LAST_LOGIN_NAME => value.as_str().is_none_or(|name| valid_login_name(name) != Some(name)),
            _ => true,
        })
        || document.legacy_source.is_some()
        || document.local_workspace.is_some()
        || !document.archive.is_empty()
    {
        return false;
    }
    static DEFAULTS: std::sync::OnceLock<Document> = std::sync::OnceLock::new();
    let defaults = DEFAULTS.get_or_init(default_document);
    document.schema == defaults.schema
        && document.params == defaults.params
        && document.selected == defaults.selected
        && document.care == defaults.care
        && document.global_formation.is_none()
        && document.holy_refine_options.is_none()
        && document.dispatch_saved_edits.is_none()
        && document.stonedun_import.is_none()
        && document.recruit_saved_care.is_none()
        && document.daily_preset_undo.is_none()
        && document.presets.len() == defaults.presets.len()
        && document.presets.iter().all(|(key, current)| defaults.presets.get(key).is_some_and(|blank|
            current.name == blank.name && current.tasks == blank.tasks && current.params == blank.params
                && current.dispatch_origin.is_none()))
}

#[cfg(windows)]
impl Store {
    pub(crate) fn first_attach_preferences(&self, raw: Option<&[u8]>) -> Result<()> {
        publication::check_clear(&self.path)?;
        if !eligible(&decode(raw)?) {
            return Err("此处已有新版任务设置，请使用单项导入保留现有资料".into());
        }
        Ok(())
    }

    /// The draft is disposable; the locked original is only replaced after the
    /// first-attach marker has recorded its exact pre-attach revision.
    pub(crate) fn import_folder_preserving_first_attach_preferences(
        &self, folder: &Path, original_raw: Option<&[u8]>,
    ) -> Result<Snapshot> {
        let Some(raw) = original_raw else { return self.import_folder(None, folder); };
        self.first_attach_preferences(Some(raw))?;
        let preferences = Preferences::from_document(&decode(Some(raw))?)?;
        let mut original_file = OpenOptions::new().write(true).create_new(true)
            .open(&self.path).map_err(|_| storage_error())?;
        original_file.write_all(raw).and_then(|_| original_file.sync_all()).map_err(|_| storage_error())?;
        drop(original_file);
        self.import_folder_with_first_attach_preferences(
            Some(&digest(raw)), folder, false, |document| preferences.apply(document),
        )
    }
}
