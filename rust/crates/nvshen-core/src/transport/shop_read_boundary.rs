//! Read-only cache closure after actual actor input drain. It sends no frame or signature.
use super::*;
impl Session {
    pub(crate) async fn sealed_read_cache(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Vec<Packet>, Cause> {
        if cancel.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        if !self.is_connected() {
            return Err(Cause::Disconnected);
        }
        let (reply, receive) = oneshot::channel();
        tokio::select! {biased;_=cancel.cancelled()=>return Err(Cause::Cancelled),sent=self.messages.send(Message::ReadBoundary{cancel:cancel.clone(),reply})=>sent.map_err(|_|Cause::Disconnected)?,}
        let value = receive.await.unwrap_or(Err(Cause::Disconnected));
        if cancel.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        value
    }
}
