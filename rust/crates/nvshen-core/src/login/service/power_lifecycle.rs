//! Reversible OS power pause; it never replays or reconnects an old operation.
use super::*;
impl LoginService {
    pub fn begin_power_pause(&self) {
        self.power_paused.store(true, Ordering::SeqCst);
        self.hold_recovery();
        self.cancel();
    }
    pub async fn drain_power_pause(&self) {
        while self.operation.lock().map(|op| op.is_some()).unwrap_or(true) {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        self.close_context().await;
    }
    pub fn resume_after_power(&self) -> Result<(), String> {
        if self.closing.load(Ordering::SeqCst)
            || self.operation.lock().map(|op| op.is_some()).unwrap_or(true)
            || self
                .context
                .try_lock()
                .map(|context| context.is_some())
                .unwrap_or(true)
        {
            return Err("电源恢复仍在收尾，未允许新操作".into());
        }
        // Old role/session was discarded. Saved auto-reconnect preference is unchanged.
        self.power_paused.store(false, Ordering::SeqCst);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn power_pause_rejects_new_operations_and_resume_does_not_clear_closing() {
        let service = LoginService::new().unwrap();
        let operation = service.begin().unwrap();
        service.begin_power_pause();
        assert!(operation.cancel.is_cancelled());
        assert!(service.begin().is_err());
        assert!(service.resume_after_power().is_err());
        service.finish(&operation);
        service.drain_power_pause().await;
        service.resume_after_power().unwrap();
        assert!(service.snapshot().await.selected.is_none());
        let next = service.begin().unwrap();
        service.finish(&next);
        service.begin_shutdown();
        service.begin_power_pause();
        service.drain_power_pause().await;
        assert!(service.resume_after_power().is_err());
        assert!(service.begin().is_err());
    }
}
