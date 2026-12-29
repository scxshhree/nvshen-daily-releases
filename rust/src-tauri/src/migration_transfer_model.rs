use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc, Mutex,
};
const IDLE: u8 = 0;
const CHOOSING: u8 = 1;
const WORKING: u8 = 2;
const PAUSED: u8 = 3;
const RESTART: u8 = 4;
const CHOOSING_RETURN: u8 = 5;
const LOCAL_WRITE: u8 = 6;
#[derive(Clone, Default)]
pub struct Gate(Arc<AtomicU8>, Arc<Mutex<Option<String>>>);
pub struct Permit {
    gate: Gate,
    owned: bool,
}
pub(crate) struct LocalWritePermit(Arc<AtomicU8>);
impl Gate {
    pub fn restore_pause(&self, error: Option<String>) {
        if let Ok(mut current) = self.1.lock() {
            *current = error;
        }
        self.0.store(PAUSED, Ordering::SeqCst);
    }
    pub fn error(&self) -> Option<String> {
        self.1
            .lock()
            .map(|value| value.clone())
            .unwrap_or_else(|_| Some("迁移状态不可用".into()))
    }
    pub fn active(&self) -> bool {
        self.0.load(Ordering::SeqCst) != IDLE
    }
    pub fn admit_new_work(&self) -> Result<(), String> {
        if self.active() {
            return Err("本机处于迁移暂停或正在传输，请查看跨设备迁移状态".into());
        }
        Ok(())
    }
    pub fn busy(&self) -> bool {
        matches!(self.0.load(Ordering::SeqCst), CHOOSING | CHOOSING_RETURN | WORKING)
    }
    pub fn paused(&self) -> bool {
        matches!(self.0.load(Ordering::SeqCst), CHOOSING_RETURN | WORKING | PAUSED | RESTART)
    }
    pub fn restart_required(&self) -> bool {
        self.0.load(Ordering::SeqCst) == RESTART
    }
    pub(crate) fn stable_hold(&self) -> bool {
        matches!(self.0.load(Ordering::SeqCst), PAUSED | RESTART)
    }
    pub(crate) fn begin_local_write(&self) -> Result<LocalWritePermit, String> {
        self.0
            .compare_exchange(IDLE, LOCAL_WRITE, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "设置或账号正在保存，或本机处于迁移暂停，请稍后重试".to_owned())?;
        Ok(LocalWritePermit(Arc::clone(&self.0)))
    }
    pub fn begin(&self) -> Result<Permit, String> {
        self.0
            .compare_exchange(IDLE, CHOOSING, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "迁移正在进行或本机仍处于迁移暂停，请先查看迁移状态")?;
        Ok(Permit { gate: self.clone(), owned: true })
    }
    pub fn begin_import(&self) -> Result<Permit, String> {
        if self.error().is_some() {
            return Err("原迁移暂停状态无法确认，未开始导入".into());
        }
        if self.0.compare_exchange(PAUSED, CHOOSING_RETURN, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
            return Ok(Permit { gate: self.clone(), owned: true });
        }
        self.begin()
    }
    pub fn resume(&self) -> Result<Permit, String> {
        self.0
            .compare_exchange(PAUSED, WORKING, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "迁移尚未收尾，或导入后需要退出并重新打开程序")?;
        Ok(Permit { gate: self.clone(), owned: true })
    }
}
impl Permit {
    pub fn returning(&self) -> bool {
        self.gate.0.load(Ordering::SeqCst) == CHOOSING_RETURN
    }
    pub fn quiesce(&self) -> Result<(), String> {
        let expected = if self.returning() { CHOOSING_RETURN } else { CHOOSING };
        self.gate
            .0
            .compare_exchange(expected, WORKING, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "迁移状态已变化")?;
        Ok(())
    }
    fn publish(&mut self, state: u8) {
        // Another request can acquire the gate as soon as this store is visible.
        self.owned = false;
        self.gate.0.store(state, Ordering::SeqCst);
    }
    pub fn finish(mut self, restart: bool) {
        self.publish(if restart { RESTART } else { PAUSED });
    }
    pub fn resumed(mut self) {
        if let Ok(mut error) = self.gate.1.lock() {
            *error = None;
        }
        self.publish(IDLE);
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        if !self.owned {
            return;
        }
        let state = self.gate.0.load(Ordering::SeqCst);
        if state == CHOOSING {
            self.gate.0.store(IDLE, Ordering::SeqCst);
        } else if matches!(state, WORKING | CHOOSING_RETURN) {
            self.gate.0.store(PAUSED, Ordering::SeqCst);
        }
    }
}
impl Drop for LocalWritePermit {
    fn drop(&mut self) {
        let _ = self.0.compare_exchange(LOCAL_WRITE, IDLE, Ordering::SeqCst, Ordering::SeqCst);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_cancel_releases_without_pausing() {
        let gate = Gate::default();
        let permit = gate.begin().unwrap();
        assert!(gate.active() && gate.busy() && !gate.paused());
        drop(permit);
        assert!(!gate.active());
    }
    #[test]
    fn local_write_excludes_transfer_without_publishing_a_migration_state() {
        let gate = Gate::default();
        let write = gate.begin_local_write().unwrap();
        assert!(gate.active() && gate.admit_new_work().is_err());
        assert!(!gate.busy() && !gate.paused() && !gate.restart_required() && !gate.stable_hold());
        assert!(gate.begin().is_err() && gate.begin_import().is_err() && gate.resume().is_err());
        assert!(gate.begin_local_write().is_err());
        drop(write);
        gate.admit_new_work().unwrap();

        let transfer = gate.begin().unwrap();
        assert!(gate.busy() && !gate.stable_hold() && gate.begin_local_write().is_err());
        transfer.quiesce().unwrap();
        assert!(!gate.stable_hold());
        transfer.finish(false);
        assert!(gate.stable_hold() && gate.begin_local_write().is_err());
        gate.resume().unwrap().resumed();
        assert!(gate.begin_local_write().is_ok());
    }
    #[test]
    fn returning_picker_holds_pause_on_cancel_failure_and_until_restart() {
        let gate = Gate::default();
        gate.restore_pause(None);
        let picker = gate.begin_import().unwrap();
        assert!(picker.returning() && gate.paused() && gate.busy());
        assert!(gate.begin().is_err() && gate.begin_import().is_err() && gate.resume().is_err());
        assert!(gate.admit_new_work().is_err());
        drop(picker);
        assert!(gate.paused() && !gate.busy());
        let invalid = gate.begin_import().unwrap();
        invalid.quiesce().unwrap();
        drop(invalid);
        assert!(gate.paused() && gate.admit_new_work().is_err());
        let valid = gate.begin_import().unwrap();
        valid.quiesce().unwrap();
        valid.finish(true);
        assert!(gate.restart_required() && gate.begin_import().is_err() && gate.resume().is_err());
    }
    #[test]
    fn concurrent_transfer_cannot_start_or_resume_original() {
        let gate = Gate::default();
        let permit = gate.begin().unwrap();
        assert!(gate.begin().is_err() && gate.resume().is_err());
        permit.quiesce().unwrap();
        assert!(gate.begin().is_err());
        assert!(gate.begin_import().is_err());
        drop(permit);
        assert!(gate.paused() && !gate.busy());
    }
    #[test]
    fn any_failure_after_pause_keeps_services_barrier_held() {
        let gate = Gate::default();
        let permit = gate.begin().unwrap();
        permit.quiesce().unwrap();
        drop(permit);
        assert!(gate.active() && gate.paused());
        let resume = gate.resume().unwrap();
        drop(resume);
        assert!(gate.active() && !gate.busy());
    }
    #[test]
    fn export_requires_explicit_resume_and_import_cannot_resume() {
        let gate = Gate::default();
        let permit = gate.begin().unwrap();
        permit.quiesce().unwrap();
        permit.finish(false);
        assert!(gate.active() && gate.paused() && !gate.restart_required());
        gate.resume().unwrap().resumed();
        assert!(!gate.active());
        let permit = gate.begin().unwrap();
        permit.quiesce().unwrap();
        permit.finish(true);
        assert!(gate.restart_required() && gate.resume().is_err() && gate.begin().is_err());
    }
    #[test]
    fn previous_owner_drop_cannot_release_next_resume_or_picker() {
        let gate = Gate::default();
        let mut exporting = gate.begin().unwrap();
        exporting.quiesce().unwrap();
        exporting.publish(PAUSED);
        let mut resuming = gate.resume().unwrap();
        drop(exporting);
        assert!(gate.busy() && gate.paused() && gate.resume().is_err());
        resuming.publish(IDLE);
        let selecting = gate.begin().unwrap();
        drop(resuming);
        assert!(gate.busy() && !gate.paused() && gate.begin().is_err());
        selecting.quiesce().unwrap();
    }
    #[test]
    fn clones_share_one_actual_transfer_owner() {
        let gate = Gate::default();
        let other = gate.clone();
        let permit = other.begin().unwrap();
        assert!(gate.begin().is_err());
        drop(permit);
        assert!(gate.begin().is_ok());
    }
    #[test]
    fn restored_invalid_marker_blocks_new_work_and_reports_the_original_error() {
        let gate = Gate::default();
        gate.restore_pause(Some("原暂停标记认证失败".into()));
        assert!(gate.active() && gate.paused() && !gate.busy());
        assert!(gate.begin().is_err());
        assert_eq!(gate.error().as_deref(), Some("原暂停标记认证失败"));
        drop(gate.resume().unwrap());
        assert!(gate.paused());
        assert!(gate.error().is_some());
    }
    #[test]
    fn preparation_started_before_transfer_cannot_admit_after_gate_changes() {
        let gate = Gate::default();
        gate.admit_new_work().unwrap();
        // A blocking preparation completed after transfer entered CHOOSING.
        let permit = gate.begin().unwrap();
        assert!(gate.admit_new_work().is_err());
        permit.quiesce().unwrap();
        assert!(gate.admit_new_work().is_err());
        permit.finish(false);
        assert!(gate.admit_new_work().is_err());
        gate.resume().unwrap().resumed();
        gate.admit_new_work().unwrap();
    }
}
