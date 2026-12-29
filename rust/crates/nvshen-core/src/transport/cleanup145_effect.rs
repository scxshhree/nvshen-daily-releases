//! Child of original recruit read. Side-effect attribution is not replay authority.
use super::*;
impl CallLife {
    pub(super) fn after_cleanup_error(&self,error:Error)->Error {
        if self.cleanup_mutated.load(Ordering::SeqCst) {Error::after(error.cause,Effect::Mutation)}else{error}
    }
}
