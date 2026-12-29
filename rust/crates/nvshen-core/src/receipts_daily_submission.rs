use super::Journal;
use std::path::Path;

impl Journal {
    pub(crate) fn require_original_daily_submission_journal(
        &self,
        original: &Path,
    ) -> Result<(), String> {
        if self.path.as_path() != original {
            return Err("Daily submission requires its original free-reward Journal".into());
        }
        crate::accounts::no_redirect(&self.path)
            .map_err(|_| "The original daily submission Journal path is redirected".into())
    }
}
