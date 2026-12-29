//! Arbitrary schedules use the existing public account batch and its native
//! LoginService/admission/receipts. This module never sends a game command.
mod model;
mod store;
mod controller;
pub use model::{Edit,Profile,Target};
pub use store::{Snapshot as ProfileSnapshot,Store};
pub(crate) use store::{Finish,Reservation};
pub use controller::{Controller,Snapshot};
#[cfg(test)]mod tests;
