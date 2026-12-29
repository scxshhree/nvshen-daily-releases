//! Monotonic desktop lifetime policy, independent of the operating system and UI.
use nvshen_core::settings::desktop::Options;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Running,
    Suspended,
    Resuming,
    Exiting,
}
impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Suspended => "suspended",
            Self::Resuming => "resuming",
            Self::Exiting => "exiting",
        }
    }
}
/// Minted before the native picker opens, never deserialized from WebView input.
#[derive(Clone, Copy)]
pub struct PickerEpoch {
    epoch: u64,
    expect_activity_pause: bool,
}
pub struct Model {
    pub options: Options,
    pub phase: Phase,
    pub epoch: u64,
    #[cfg(target_os = "android")]
    pub activity_foreground_seen: bool,
    #[cfg(target_os = "android")]
    pub main_webview_loaded: bool,
    pub tray: bool,
    pub hook: bool,
    pub sleep_held: bool,
    pub resume_requested: bool,
    pub clean: bool,
    pub worker: Option<u64>,
    pub last_tick: std::time::Instant,
    pub error: Option<String>,
    #[cfg(windows)]
    pub tray_care_error: Option<String>,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            options: Options::default(),
            phase: Phase::Running,
            epoch: 0,
            #[cfg(target_os = "android")]
            activity_foreground_seen: false,
            #[cfg(target_os = "android")]
            main_webview_loaded: false,
            tray: false,
            hook: false,
            sleep_held: false,
            resume_requested: false,
            clean: false,
            worker: None,
            last_tick: std::time::Instant::now(),
            error: None,
            #[cfg(windows)]
            tray_care_error: None,
        }
    }
}
impl Model {
    pub fn visible_error(&self) -> Option<String> {
        #[cfg(windows)]
        if self.error.is_none() {
            return self.tray_care_error.clone();
        }
        self.error.clone()
    }

    #[cfg(windows)]
    pub fn observe_tray_care_error(&mut self, error: Option<String>) -> bool {
        if self.tray_care_error == error {
            return false;
        }
        self.tray_care_error = error;
        true
    }

    pub fn hide_on_close(&self, star_owner: bool, selfcheck: bool) -> bool {
        self.phase != Phase::Exiting
            && self.options.close_to_tray
            && self.tray
            && !star_owner
            && !selfcheck
    }
    pub fn needs_sleep(&self, care_active: bool) -> bool {
        self.phase == Phase::Running && self.options.prevent_sleep && care_active
    }
    pub fn suspend(&mut self) -> bool {
        if self.phase == Phase::Exiting {
            return false;
        }
        if self.phase == Phase::Suspended {
            return false;
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.phase = Phase::Suspended;
        self.clean = false;
        self.resume_requested = false;
        true
    }
    pub fn resume(&mut self) {
        if self.phase == Phase::Suspended {
            self.resume_requested = true;
            self.phase = Phase::Resuming;
        }
    }
    /// Android sends a matched Activity pause/resume pair. Windows resume
    /// broadcasts also infer a missed suspend; mobile foreground never does.
    pub fn power_signal(&mut self, resume: bool, infer_suspend: bool) -> bool {
        let fresh = if resume {
            if infer_suspend && self.phase == Phase::Running {
                self.suspend()
            } else {
                false
            }
        } else {
            self.suspend()
        };
        if resume {
            self.resume();
        }
        fresh
    }
    pub fn recover_mobile_foreground(&mut self, epoch: u64, native_resumed: bool) -> bool {
        if !native_resumed || self.epoch != epoch || self.phase != Phase::Suspended {
            return false;
        }
        self.resume();
        true
    }
    pub fn picker_begin(&self, expect_activity_pause: bool) -> Result<PickerEpoch, String> {
        if self.phase != Phase::Running {
            return Err("系统正在暂停、恢复或退出，未打开迁移文件选择器".into());
        }
        Ok(PickerEpoch {
            epoch: self.epoch,
            expect_activity_pause,
        })
    }
    /// Android's own picker contributes exactly one native pause/resume pair.
    /// Its foreground result does not reopen any gameplay controller.
    pub fn picker_foreground(&self, ticket: PickerEpoch) -> Result<Option<u64>, String> {
        if self.phase == Phase::Exiting {
            return Err("程序正在退出，迁移文件选择已失效".into());
        }
        if !ticket.expect_activity_pause {
            return if self.epoch == ticket.epoch && self.phase == Phase::Running {
                Ok(Some(self.epoch))
            } else {
                Err("选择迁移文件期间系统电源状态已变化".into())
            };
        }
        if self.epoch == ticket.epoch && self.phase == Phase::Running {
            return Ok(None);
        }
        if self.epoch != ticket.epoch.wrapping_add(1) {
            return Err("选择迁移文件后再次暂停，原迁移请求已失效".into());
        }
        match self.phase {
            Phase::Suspended => Ok(None),
            Phase::Resuming if self.resume_requested => Ok(Some(self.epoch)),
            _ => Err("迁移文件选择没有原生前台恢复依据".into()),
        }
    }
    pub fn picker_recheck(&self, ticket: PickerEpoch, epoch: u64) -> Result<(), String> {
        if self.picker_foreground(ticket)? != Some(epoch) {
            return Err("原迁移前台状态已变化，连接保持暂停".into());
        }
        Ok(())
    }
    pub fn finish_worker(&mut self, epoch: u64) {
        if self.worker == Some(epoch) {
            self.worker = None;
        }
    }
    /// The Activity is foreground again while a stable migration hold still
    /// pauses every native owner. This changes only the physical lifecycle;
    /// an in-progress picker/transfer must retain its original foreground epoch.
    pub fn settle_held_foreground(&mut self, epoch: u64, transfer_busy: bool) -> bool {
        if transfer_busy
            || self.worker != Some(epoch)
            || !self.resume_requested
            || !self.running(epoch)
        {
            return false;
        }
        self.finish_worker(epoch);
        true
    }
    pub fn exit(&mut self) {
        self.phase = Phase::Exiting;
        self.resume_requested = false;
        self.epoch = self.epoch.wrapping_add(1);
    }
    pub fn running(&mut self, epoch: u64) -> bool {
        if self.epoch != epoch || self.phase != Phase::Resuming || !self.clean {
            return false;
        }
        self.phase = Phase::Running;
        self.resume_requested = false;
        self.error = None;
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn successful_tray_care_read_clears_only_its_own_warning() {
        let mut state = Model::default();
        assert!(state.observe_tray_care_error(Some("mixed caretaker snapshot".into())));
        assert!(!state.observe_tray_care_error(Some("mixed caretaker snapshot".into())));
        assert_eq!(
            state.visible_error().as_deref(),
            Some("mixed caretaker snapshot")
        );
        state.error = Some("power hook error".into());
        assert_eq!(state.visible_error().as_deref(), Some("power hook error"));
        assert!(state.observe_tray_care_error(None));
        assert!(!state.observe_tray_care_error(None));
        assert_eq!(state.visible_error().as_deref(), Some("power hook error"));
        state.error = None;
        assert_eq!(state.visible_error(), None);
    }

    #[test]
    fn tray_fallback_selfcheck_stargod_and_explicit_exit_keep_a_reachable_owner() {
        let mut state = Model::default();
        assert!(!state.hide_on_close(false, false));
        state.tray = true;
        assert!(state.hide_on_close(false, false));
        assert!(!state.hide_on_close(true, false));
        assert!(!state.hide_on_close(false, true));
        state.options.close_to_tray = false;
        assert!(!state.hide_on_close(false, false));
        state.options.close_to_tray = true;
        state.exit();
        assert!(!state.hide_on_close(false, false));
    }
    #[test]
    fn second_suspend_revokes_delayed_resume_without_releasing_a_newer_worker() {
        let mut s = Model::default();
        assert!(s.suspend());
        let old = s.epoch;
        s.worker = Some(old);
        s.clean = true;
        s.resume();
        assert!(s.suspend());
        assert_ne!(s.epoch, old);
        assert!(!s.resume_requested);
        assert!(!s.clean);
        assert!(!s.running(old));
        s.finish_worker(old);
        assert_eq!(s.worker, None);
        s.resume();
        let new = s.epoch;
        s.worker = Some(new);
        s.finish_worker(old);
        assert_eq!(s.worker, Some(new));
        s.clean = true;
        assert!(s.running(new));
    }
    #[test]
    fn power_notifications_coalesce_and_exit_revokes_every_old_resume() {
        let mut state = Model::default();
        state.options.prevent_sleep = true;
        assert!(state.needs_sleep(true));
        assert!(!state.needs_sleep(false));
        assert!(state.suspend());
        let epoch = state.epoch;
        assert!(!state.suspend());
        assert!(!state.needs_sleep(true));
        state.resume();
        assert!(!state.running(epoch));
        state.clean = true;
        assert!(state.running(epoch));
        state.suspend();
        let old = state.epoch;
        state.clean = true;
        state.resume();
        state.exit();
        assert!(!state.running(old));
        assert!(!state.needs_sleep(true));
    }
}

#[cfg(test)]
mod mobile_tests {
    use super::*;
    #[test]
    fn missed_mobile_resume_requires_native_activity_and_original_cleanup() {
        let mut state = Model::default();
        state.power_signal(false, false);
        let epoch = state.epoch;
        assert!(!state.recover_mobile_foreground(epoch, false));
        assert_eq!(state.phase, Phase::Suspended);
        assert!(state.recover_mobile_foreground(epoch, true));
        assert_eq!(state.phase, Phase::Resuming);
        assert!(
            !state.running(epoch),
            "native resume does not skip connection drain"
        );
        state.clean = true;
        assert!(state.running(epoch));
        assert!(!state.recover_mobile_foreground(epoch, true));
    }

    #[test]
    fn mobile_recovery_cannot_reopen_an_old_epoch_or_exiting_application() {
        let mut state = Model::default();
        state.power_signal(false, false);
        let first = state.epoch;
        state.power_signal(true, false);
        state.power_signal(false, false);
        assert!(!state.recover_mobile_foreground(first, true));
        assert_eq!(state.phase, Phase::Suspended);
        let current = state.epoch;
        assert!(state.recover_mobile_foreground(current, true));
        state.exit();
        assert!(!state.recover_mobile_foreground(state.epoch, true));
        assert_eq!(state.phase, Phase::Exiting);
    }

    #[test]
    fn mobile_activity_initial_and_duplicate_resume_never_infer_a_suspend() {
        let mut state = Model::default();
        assert!(!state.power_signal(true, false));
        assert_eq!(state.phase, Phase::Running);
        assert_eq!(state.epoch, 0);
        assert!(state.power_signal(false, false));
        let paused = state.epoch;
        assert!(!state.power_signal(false, false));
        assert_eq!(state.epoch, paused);
        assert!(!state.power_signal(true, false));
        assert_eq!(state.phase, Phase::Resuming);
        assert!(
            !state.running(paused),
            "foreground cannot bypass original cleanup"
        );
        state.clean = true;
        assert!(state.running(paused));
        assert!(!state.power_signal(true, false));
        assert_eq!(state.epoch, paused);
        assert_eq!(state.phase, Phase::Running);
    }
    #[test]
    fn mobile_second_pause_invalidates_a_pending_foreground_commit_and_exit_stays_final() {
        let mut state = Model::default();
        state.power_signal(false, false);
        let first = state.epoch;
        state.worker = Some(first);
        state.clean = true;
        state.power_signal(true, false);
        assert!(state.power_signal(false, false));
        let second = state.epoch;
        assert_ne!(first, second);
        assert_eq!(state.phase, Phase::Suspended);
        assert!(!state.clean);
        assert!(!state.resume_requested);
        assert!(!state.running(first));
        state.finish_worker(first);
        state.power_signal(true, false);
        state.worker = Some(second);
        state.finish_worker(first);
        assert_eq!(state.worker, Some(second));
        state.clean = true;
        assert!(state.running(second));
        state.exit();
        let exiting = state.epoch;
        assert!(!state.power_signal(false, false));
        assert!(!state.power_signal(true, false));
        assert_eq!(state.epoch, exiting);
        assert_eq!(state.phase, Phase::Exiting);
        assert!(!state.running(second));
    }
    #[test]
    fn windows_resume_keeps_the_original_missing_suspend_fallback() {
        let mut state = Model::default();
        assert!(state.power_signal(true, true));
        assert_eq!(state.phase, Phase::Resuming);
        assert_eq!(state.epoch, 1);
        assert!(!state.clean);
        assert!(!state.power_signal(true, true));
        assert_eq!(state.epoch, 1);
    }
}

#[cfg(test)]
mod picker_tests {
    use super::*;
    #[test]
    fn android_native_picker_foreground_can_transfer_while_gameplay_stays_paused() {
        let mut state = Model::default();
        let ticket = state.picker_begin(true).unwrap();
        assert_eq!(state.picker_foreground(ticket).unwrap(), None);
        state.power_signal(false, false);
        let paused = state.epoch;
        assert_eq!(state.picker_foreground(ticket).unwrap(), None);
        state.worker = Some(paused);
        state.power_signal(true, false);
        assert_eq!(state.picker_foreground(ticket).unwrap(), Some(paused));
        state.picker_recheck(ticket, paused).unwrap();
        assert_eq!(state.phase, Phase::Resuming);
        assert!(state.resume_requested);
        assert!(
            !state.clean,
            "picker admission cannot claim original cleanup finished"
        );
        // Actual service drain completes before the same foreground ticket is
        // checked again. No Model::running or service resume was needed.
        state.clean = true;
        state.picker_recheck(ticket, paused).unwrap();
        assert_eq!(state.phase, Phase::Resuming);
    }
    #[test]
    fn android_second_pause_or_exit_invalidates_picker_before_or_after_original_drain() {
        for before_drain in [true, false] {
            let mut state = Model::default();
            let ticket = state.picker_begin(true).unwrap();
            state.power_signal(false, false);
            state.power_signal(true, false);
            let foreground = state.epoch;
            if !before_drain {
                state.clean = true;
            }
            state.power_signal(false, false);
            assert!(state.picker_recheck(ticket, foreground).is_err());
            state.power_signal(true, false);
            assert!(state.picker_foreground(ticket).is_err());
            assert_eq!(state.phase, Phase::Resuming);
        }
        let mut state = Model::default();
        let ticket = state.picker_begin(true).unwrap();
        state.power_signal(false, false);
        state.power_signal(true, false);
        let epoch = state.epoch;
        state.exit();
        assert!(state.picker_recheck(ticket, epoch).is_err());
        assert!(!state.running(epoch));
    }
    #[test]
    fn canceled_picker_releases_only_to_original_clean_power_resume_epoch() {
        let mut state = Model::default();
        let ticket = state.picker_begin(true).unwrap();
        state.power_signal(false, false);
        let epoch = state.epoch;
        state.worker = Some(epoch);
        state.power_signal(true, false);
        assert_eq!(state.picker_foreground(ticket).unwrap(), Some(epoch));
        // Dropping the choosing gate schedules normal cleanup; its original
        // clean+five-second host worker still owns Model::running.
        state.finish_worker(epoch);
        assert!(!state.running(epoch));
        state.worker = Some(epoch);
        state.clean = true;
        assert!(state.running(epoch));
        state.finish_worker(epoch);
        assert_eq!(state.phase, Phase::Running);
        assert!(state.picker_foreground(ticket).is_err());
    }
    #[test]
    fn desktop_picker_accepts_unchanged_foreground_but_never_borrows_an_os_resume() {
        let mut state = Model::default();
        let ticket = state.picker_begin(false).unwrap();
        assert_eq!(state.picker_foreground(ticket).unwrap(), Some(0));
        state.picker_recheck(ticket, 0).unwrap();
        state.power_signal(false, true);
        state.power_signal(true, true);
        assert!(state.picker_foreground(ticket).is_err());
        assert!(state.picker_begin(false).is_err());
    }
}

#[cfg(test)]
mod held_foreground_tests {
    use super::*;
    #[test]
    fn migration_held_foreground_requires_own_clean_worker_and_preserves_picker_epoch() {
        let mut state = Model::default();
        let ticket = state.picker_begin(true).unwrap();
        state.power_signal(false, false);
        let epoch = state.epoch;
        state.worker = Some(epoch);
        state.power_signal(true, false);
        assert!(!state.settle_held_foreground(epoch, false));
        state.clean = true;
        assert!(
            !state.settle_held_foreground(epoch, true),
            "busy chooser/transfer retains its original foreground ticket"
        );
        assert_eq!(state.phase, Phase::Resuming);
        state.picker_recheck(ticket, epoch).unwrap();
        state.finish_worker(epoch);
        assert!(!state.settle_held_foreground(epoch, false));
        state.worker = Some(epoch);
        assert!(state.settle_held_foreground(epoch, false));
        assert_eq!(state.phase, Phase::Running);
        assert!(!state.resume_requested);
        assert!(state.worker.is_none());
        assert!(
            !state.settle_held_foreground(epoch, false),
            "a finished worker cannot grant a second commit"
        );
    }
    #[test]
    fn migration_held_foreground_never_commits_after_second_pause_or_exit() {
        for exit in [false, true] {
            let mut state = Model::default();
            state.power_signal(false, false);
            let first = state.epoch;
            state.worker = Some(first);
            state.clean = true;
            state.power_signal(true, false);
            if exit {
                state.exit();
            } else {
                state.power_signal(false, false);
            }
            assert!(!state.settle_held_foreground(first, false));
            assert_eq!(
                state.phase,
                if exit {
                    Phase::Exiting
                } else {
                    Phase::Suspended
                }
            );
            state.finish_worker(first);
            assert!(state.worker.is_none());
        }
    }
}
