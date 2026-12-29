use super::{prepare_auto_gem, start_prepared_auto_gem, AutoGemInput, Controller, Snapshot};
use nvshen_core::batch::Status;
use serde::Serialize;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::Manager;

const INTERVAL: Duration = Duration::from_secs(8 * 3600 + 300);
const BUSY_RETRY: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct AutoGemRepeat(Mutex<Repeat>);

#[derive(Default)]
struct Repeat {
    stamp: u64,
    input: Option<AutoGemInput>,
    due: Option<Instant>,
    run_id: Option<String>,
    awaiting_finish: bool,
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepeatView {
    armed: bool,
    next_at_ms: Option<u64>,
    run_id: Option<String>,
    error: Option<String>,
    selection: Option<AutoGemInput>,
}

impl Repeat {
    fn invalidate(&mut self) {
        self.stamp = self.stamp.wrapping_add(1);
    }

    fn view(&self) -> RepeatView {
        let wall = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let now = Instant::now();
        RepeatView {
            armed: self.input.is_some(),
            next_at_ms: self.due.map(|when| (wall + when.saturating_duration_since(now)).as_millis() as u64),
            run_id: self.run_id.clone(),
            error: self.error.clone(),
            selection: self.input.clone(),
        }
    }

    fn disarm(&mut self, error: Option<String>) {
        self.invalidate();
        self.input = None;
        self.due = None;
        self.error = error;
    }

    fn arm(&mut self, input: AutoGemInput, now: Instant) {
        self.invalidate();
        self.input = Some(input);
        self.due = Some(now + INTERVAL);
        self.awaiting_finish = false;
        self.error = None;
    }

    fn record_start(&mut self, id: String) {
        self.invalidate();
        self.run_id = Some(id);
        self.awaiting_finish = true;
        self.due = None;
        self.error = None;
    }

    fn terminal_error(&self, batch: &Snapshot) -> Option<&'static str> {
        if batch.run_id != self.run_id || batch.rows.is_empty() {
            Some("上次占领批次的结果已变更，定时已停止")
        } else if batch.cleanup_error.is_some() || batch.holds_sessions {
            Some("上次占领批次未确认收尾，定时已停止")
        } else if batch.rows.iter().any(|row| row.status == Status::Pending || row.history_error.is_some()) {
            Some("上次占领批次有结果待核实，定时已停止")
        } else if batch.rows.iter().any(|row| row.status == Status::Cancelled) {
            Some("上次占领批次已停止，定时已关闭")
        } else {
            None
        }
    }

    fn has_pending(&self, batch: &Snapshot) -> bool {
        self.run_id.is_some() && batch.run_id == self.run_id
            && batch.rows.iter().any(|row| row.status == Status::Pending || row.history_error.is_some())
    }

    fn observe(&mut self, batch: &Snapshot, now: Instant) {
        if !self.awaiting_finish {
            return;
        }
        if batch.run_id == self.run_id && batch.active {
            return;
        }
        self.awaiting_finish = false;
        if self.input.is_none() {
            return;
        }
        if let Some(error) = self.terminal_error(batch) {
            self.disarm(Some(error.into()));
        } else {
            self.due = Some(now + INTERVAL);
        }
    }
}

impl AutoGemRepeat {
    fn lock(&self) -> Result<MutexGuard<'_, Repeat>, String> {
        self.0.lock().map_err(|_| "自动上宝石定时状态不可用".into())
    }

    pub(super) fn before_manual(&self, input: &AutoGemInput) -> Result<u64, String> {
        let state = self.lock()?;
        if state.input.as_ref().is_some_and(|armed| armed != input) {
            return Err("定时已按另一组选项开启，修改前请先关闭定时".into());
        }
        Ok(state.stamp)
    }

    pub(super) fn start_manual(
        &self, stamp: u64, start: impl FnOnce() -> Result<String, String>,
    ) -> Result<String, String> {
        let mut state = self.lock()?;
        if state.stamp != stamp {
            return Err("自动上宝石状态已变化，未启动批次".into());
        }
        let id = start()?;
        state.record_start(id.clone());
        Ok(id)
    }

    pub(super) fn disarm_if_owned(&self, id: &str) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.run_id.as_deref() == Some(id) {
            state.disarm(None);
        }
        Ok(())
    }
}

#[tauri::command]
pub fn auto_gem_repeat_snapshot(repeat: tauri::State<'_, AutoGemRepeat>) -> Result<RepeatView, String> {
    Ok(repeat.lock()?.view())
}

#[tauri::command]
pub async fn set_auto_gem_repeat(
    app: tauri::AppHandle, input: Option<AutoGemInput>,
) -> Result<RepeatView, String> {
    let repeat = app.state::<AutoGemRepeat>();
    let Some(input) = input else {
        let mut state = repeat.lock()?;
        state.disarm(None);
        return Ok(state.view());
    };
    let stamp = repeat.before_manual(&input)?;
    let controller = app.state::<Controller>();
    prepare_auto_gem(&app, input.clone()).await?;
    let mut state = repeat.lock()?;
    let batch = controller.progress()?;
    if state.stamp != stamp || batch.active || batch.holds_sessions {
        return Err("批次状态已变化或仍在收尾，未开启定时".into());
    }
    if state.has_pending(&batch) {
        return Err("上次占领批次有结果待核实，未开启定时".into());
    }
    crate::migration_transfer::admit_new_work(&app)?;
    state.arm(input, Instant::now());
    Ok(state.view())
}

#[tauri::command]
pub fn stop_auto_gem_repeat(app: tauri::AppHandle) -> Result<RepeatView, String> {
    let repeat = app.state::<AutoGemRepeat>();
    let mut state = repeat.lock()?;
    state.disarm(None);
    if let Some(id) = &state.run_id {
        app.state::<Controller>().stop_if_active(id)?;
    }
    Ok(state.view())
}

async fn auto_gem_tick(app: &tauri::AppHandle) -> Result<(), String> {
    let repeat = app.state::<AutoGemRepeat>();
    let controller = app.state::<Controller>();
    let (stamp, input) = {
        let mut state = repeat.lock()?;
        if !state.awaiting_finish && state.due.is_none_or(|due| due > Instant::now()) {
            return Ok(());
        }
        let batch = controller.progress()?;
        let now = Instant::now();
        state.observe(&batch, now);
        if state.due.is_none_or(|due| due > now) {
            return Ok(());
        }
        if batch.active || batch.holds_sessions || crate::migration_transfer::admit_new_work(app).is_err() {
            state.due = Some(now + BUSY_RETRY);
            return Ok(());
        }
        (state.stamp, state.input.clone().ok_or("定时选择不完整")?)
    };
    let prepared = prepare_auto_gem(app, input).await;
    let mut state = repeat.lock()?;
    if state.stamp != stamp {
        return Ok(());
    }
    if crate::migration_transfer::admit_new_work(app).is_err() {
        state.due = Some(Instant::now() + BUSY_RETRY);
        return Ok(());
    }
    let batch = controller.progress()?;
    if batch.active || batch.holds_sessions {
        state.due = Some(Instant::now() + BUSY_RETRY);
        return Ok(());
    }
    match prepared.and_then(|request| start_prepared_auto_gem(app, &controller, request)) {
        Ok(id) => state.record_start(id),
        Err(error) => state.disarm(Some(error)),
    }
    Ok(())
}

pub(crate) fn start_auto_gem_timer(app: &tauri::AppHandle) {
    let owner = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(POLL).await;
            if crate::shutdown::is_closing(&owner) {
                break;
            }
            if let Err(error) = auto_gem_tick(&owner).await {
                if let Ok(mut state) = owner.state::<AutoGemRepeat>().lock() {
                    state.disarm(Some(error));
                }
            }
        }
    });
}

pub(crate) fn disarm_auto_gem_on_exit(app: &tauri::AppHandle) {
    if let Some(owner) = app.try_state::<AutoGemRepeat>() {
        if let Ok(mut state) = owner.lock() {
            state.disarm(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvshen_core::{accounts::Binding, batch::Row, login::Channel};

    fn input() -> AutoGemInput {
        serde_json::from_value(serde_json::json!({
            "ids":["selected"],"accountRevision":"a","settingsRevision":"b",
            "dryRun":false,"vipGate":5,"buy":false,"maxBuy":0
        })).unwrap()
    }

    fn snapshot(status: Status, active: bool) -> Snapshot {
        Snapshot {
            run_id: Some("gem-run".into()),
            active,
            rows: vec![Row {
                id: "selected".into(), account: "fixture".into(), channel: Channel::Gjx,
                role: Binding { rid: 7, server_id: "ns_471".into(), name: "Fixture".into() },
                status, phase: "idle".into(), connected: false, detail: String::new(),
                results: vec![], steps: vec![], remaining: vec![], history_id: None,
                history_error: None, resources_queried: 0,
            }],
            ..Snapshot::default()
        }
    }

    #[test]
    fn auto_gem_repeat_waits_eight_hours_and_five_minutes_after_cleanup() {
        let now = Instant::now();
        let mut state = Repeat::default();
        state.arm(input(), now);
        assert_eq!(state.due, Some(now + Duration::from_secs(29_100)));
        state.record_start("gem-run".into());
        let finished = now + Duration::from_secs(1800);
        state.observe(&snapshot(Status::Running, true), finished);
        assert!(state.awaiting_finish && state.due.is_none());
        state.observe(&snapshot(Status::Completed, false), finished);
        assert_eq!(state.due, Some(finished + INTERVAL));
        assert!(!state.awaiting_finish);
    }

    #[test]
    fn auto_gem_repeat_disarms_pending_cancelled_or_missing_terminal_results() {
        let now = Instant::now();
        for batch in [
            snapshot(Status::Pending, false),
            snapshot(Status::Cancelled, false),
            Snapshot { holds_sessions: true, ..snapshot(Status::Completed, false) },
            Snapshot { run_id: Some("different".into()), ..snapshot(Status::Completed, false) },
        ] {
            let mut state = Repeat::default();
            state.arm(input(), now);
            state.record_start("gem-run".into());
            state.observe(&batch, now);
            assert!(state.input.is_none() && state.due.is_none() && state.error.is_some());
        }
    }

    #[test]
    fn auto_gem_repeat_disarming_revokes_inflight_manual_preparation() {
        let owner = AutoGemRepeat::default();
        let input = input();
        owner.lock().unwrap().arm(input.clone(), Instant::now());
        let stamp = owner.before_manual(&input).unwrap();
        let mut changed = input;
        changed.vip_gate = 6;
        assert!(owner.before_manual(&changed).is_err());
        owner.lock().unwrap().disarm(None);
        assert!(owner.start_manual(stamp, || panic!("revoked preparation must not start")).is_err());
    }
}
