//! Canonical digest of the original typed proof, not a current directory hash.
use super::*;

impl ImportProof {
    pub(in crate::settings::stonedun) fn original_provenance_sha256(
        &self, source: &Path,
    ) -> Result<String> {
        self.validate_shape()?;
        if !self.has_caretaker_provenance()
            || !self.source.is_absolute() || self.source != source
        {
            return Err(invalid());
        }
        let tuple = ("stonedun-import-provenance-v1", self);
        let raw = serde_json::to_vec(&tuple).map_err(|_| invalid())?;
        Ok(digest(&raw))
    }
}
