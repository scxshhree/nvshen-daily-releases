//! Child of stargod::access; opaque handles remain on the backend.
use super::*;
impl Window {
    pub(crate) fn current_for(
        &self,
        identity: &Identity,
        nonce: crate::assets::SessionNonce,
    ) -> Result<()> {
        if self.0.cancel.is_cancelled() || &self.0.identity != identity || self.0.nonce != nonce {
            return Err(Error::Access);
        }
        Ok(())
    }
}
