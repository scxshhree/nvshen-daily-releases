//! Manual battle-body refinement. All commands and receipts remain native.
pub(crate) mod domain;
pub mod public;
pub(crate) mod admission;
pub(crate) mod receipts;
pub(crate) mod engine;
pub(crate) use domain::*;
#[cfg(test)] mod tests;
