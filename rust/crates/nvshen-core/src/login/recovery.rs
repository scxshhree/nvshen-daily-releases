use serde::Serialize;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub attempts: u8,
    pub paused: bool,
    pub error: String,
    pub epoch: u64,
}

#[derive(Default)]
pub struct Recovery {
    snapshot: Snapshot,
    due: Option<Instant>,
    last_recovered: Option<Instant>,
}

impl Recovery {
    pub fn eligible(&mut self, now: Instant, connected: bool) -> bool {
        if connected || self.snapshot.paused {
            return false;
        }
        if self
            .last_recovered
            .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(60))
        {
            self.snapshot.paused = true;
            self.snapshot.error = "重连后短时间再次断开，请检查同账号游戏客户端".into();
            return false;
        }
        if self.snapshot.attempts >= 3 {
            self.snapshot.paused = true;
            return false;
        }
        self.due.is_none_or(|due| now >= due)
    }
    pub fn begin(&mut self, manual: bool) {
        if manual {
            self.reset();
        }
        self.snapshot.attempts += 1;
        self.snapshot.error.clear();
    }
    pub fn reset(&mut self) {
        self.snapshot.attempts = 0;
        self.snapshot.paused = false;
        self.snapshot.error.clear();
        self.due = None;
        self.last_recovered = None;
    }
    pub fn failed(&mut self, now: Instant, error: String) {
        self.snapshot.error = error;
        self.snapshot.paused = self.snapshot.attempts >= 3;
        self.due =
            Some(now + Duration::from_secs(if self.snapshot.attempts == 1 { 15 } else { 45 }));
    }
    pub fn pause(&mut self, error: String) {
        self.snapshot.paused = true;
        self.snapshot.error = error;
    }
    pub fn succeeded(&mut self, now: Instant) {
        self.snapshot.attempts = 0;
        self.snapshot.paused = false;
        self.snapshot.error.clear();
        self.due = None;
        self.last_recovered = Some(now);
        self.snapshot.epoch += 1;
    }
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backoff_is_bounded_and_manual_retry_resets_pause() {
        let now = Instant::now();
        let mut recovery = Recovery::default();
        assert!(!recovery.eligible(now, true));
        assert!(recovery.eligible(now, false));
        recovery.begin(false);
        recovery.failed(now, "fixture".into());
        assert!(!recovery.eligible(now + Duration::from_secs(14), false));
        assert!(recovery.eligible(now + Duration::from_secs(15), false));
        recovery.begin(false);
        recovery.failed(now + Duration::from_secs(15), "fixture".into());
        assert!(!recovery.eligible(now + Duration::from_secs(59), false));
        assert!(recovery.eligible(now + Duration::from_secs(60), false));
        recovery.begin(false);
        recovery.failed(now + Duration::from_secs(60), "fixture".into());
        assert!(!recovery.eligible(now + Duration::from_secs(3600), false));
        assert!(recovery.snapshot().paused);
        recovery.begin(true);
        assert_eq!(recovery.snapshot().attempts, 1);
        assert!(!recovery.snapshot().paused);
    }
    #[test]
    fn quick_repeated_disconnect_pauses_without_changing_epoch() {
        let now = Instant::now();
        let mut recovery = Recovery::default();
        recovery.begin(false);
        recovery.succeeded(now);
        assert_eq!(recovery.snapshot().epoch, 1);
        assert!(!recovery.eligible(now + Duration::from_secs(59), false));
        assert!(recovery.snapshot().paused);
        assert_eq!(recovery.snapshot().epoch, 1);
        recovery.reset();
        assert!(recovery.eligible(now + Duration::from_secs(60), false));
    }
}
