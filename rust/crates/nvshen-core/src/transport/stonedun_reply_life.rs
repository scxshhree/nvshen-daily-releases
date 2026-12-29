//! A real oneshot receiver lifetime, shared by single and full-loop replies.
use super::*;
use std::{future::Future, pin::Pin};

mod sealed {
    pub trait Sender {}
    impl<T: Send> Sender for tokio::sync::oneshot::Sender<T> {}
}

pub(super) trait ReplyLife: sealed::Sender + Send + Sync {
    fn is_closed(&self) -> bool;
    fn closed(&mut self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

impl<T: Send> ReplyLife for oneshot::Sender<T> {
    fn is_closed(&self) -> bool { oneshot::Sender::is_closed(self) }
    fn closed(&mut self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(oneshot::Sender::closed(self))
    }
}
