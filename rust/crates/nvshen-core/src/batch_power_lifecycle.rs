//! Reversible pause of the existing coordinator; enabled intent and receipts stay owned.
use super::*;
impl Controller {
    pub fn power_is_paused(&self) -> bool {
        self.power_paused.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub fn power_care_owned(&self) -> bool {
        self.state
            .lock()
            .ok()
            .is_some_and(|state| state.caretaker.is_some())
    }
    pub fn power_care_active(&self) -> bool {
        self.state.lock().ok().is_some_and(|state| {
            state
                .caretaker
                .as_ref()
                .is_some_and(|owner| !owner.is_cancelled())
        })
    }
    pub fn begin_power_pause(&self) {
        self.power_paused
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.power_changed.notify_one();
        if let Ok(mut state) = self.state.lock() {
            // Only a power-origin cancellation keeps the saved intent. A user
            // stop already in flight remains irreversible and still disables.
            if !state.cancel.is_cancelled(){state.preserve_care_intent=true;}
            state.snapshot.stopping = state.snapshot.active;
            state.cancel.cancel();
            if let Some(coordinator) = &state.caretaker {
                coordinator.cancel_turn();
            }
            let mut failure = None;
            for driver in &state.drivers {
                if let Err(error) = guarded_cancel(driver) {
                    failure = Some(error);
                }
            }
            if failure.is_some() {
                state.snapshot.cleanup_error = failure;
            }
            if let Some(probe) = state
                .caretaker_turn
                .as_ref()
                .and_then(|turn| turn.probe.as_ref())
            {
                let _ = guarded_cancel(probe);
            }
            // Never cancel the coordinator or append enabled=false for a power pause.
        }
    }
    pub async fn drain_power_pause(&self) -> Result<(), String> {
        loop {
            let snapshot = self.snapshot().await;
            if snapshot.active {
                tokio::time::sleep(Duration::from_millis(20)).await;
                continue;
            }
            // The same coordinator alone closes its turn; the host only waits. This
            // avoids two concurrent disconnect/settle callers for one retained owner.
            let has_turn = self
                .state
                .lock()
                .map_err(|_| "电源暂停托管状态不可用")?
                .caretaker_turn
                .is_some();
            if has_turn {
                tokio::time::sleep(Duration::from_millis(20)).await;
                continue;
            }
            let snapshot = self.snapshot().await;
            if snapshot.active {
                continue;
            }
            if snapshot.holds_sessions {
                if let Some(id) = snapshot.run_id.as_ref() {
                    self.disconnect_all(id).await?;
                    continue;
                }
            }
            let state = self.state.lock().map_err(|_| "电源暂停托管状态不可用")?;
            if state.caretaker_turn.is_some()
                || !state.drivers.is_empty()
                || state.care_work.is_some()
            {
                return Err("电源暂停原拥有者收尾未完成，原记录保留".into());
            }
            return Ok(());
        }
    }
    pub fn resume_after_power(&self) -> Result<(), String> {
        let state = self.state.lock().map_err(|_| "电源恢复托管状态不可用")?;
        if state.closing
            || state.snapshot.active
            || state.caretaker_turn.is_some()
            || !state.drivers.is_empty()
            || state.care_work.is_some()
        {
            return Err("电源恢复原连接仍未释放，未重启任务".into());
        }
        self.power_paused
            .store(false, std::sync::atomic::Ordering::SeqCst);
        self.power_changed.notify_one();
        Ok(())
    }
}
