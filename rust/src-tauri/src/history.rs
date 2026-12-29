use nvshen_core::history::{Page, Query, Record, Store};
use std::path::Path;
use tauri::Manager;

fn store(folder: &Path) -> Store {
    Store::new(&folder.join("run-history-v1.sqlite3"))
}

#[tauri::command]
pub async fn execution_history(app: tauri::AppHandle, query: Query) -> Result<Page, String> {
    tauri::async_runtime::spawn_blocking(move || store(&super::data_generation::folder(&app)?).list(&query))
    .await
    .map_err(|_| "执行历史查询未完成")?
}

#[tauri::command]
pub async fn execution_history_record(
    app: tauri::AppHandle, id: String, date_from: Option<String>, date_to: Option<String>,
) -> Result<Option<Record>, String> {
    tauri::async_runtime::spawn_blocking(move ||
        store(&super::data_generation::folder(&app)?).get_between(&id, date_from.as_deref(), date_to.as_deref()))
        .await.map_err(|_| "执行记录查询未完成")?
}

const COPY_ERROR: &str = "执行记录或账号来源无法核实，未复制";

#[tauri::command]
pub async fn execution_history_copy(
    window: tauri::Window, app: tauri::AppHandle, id: String, generation: u64, rid: u32,
    server_id: String,
) -> Result<Record, String> {
    if window.label() != "main" || id.len() != 36 || server_id.len() > 128 {
        return Err(COPY_ERROR.into());
    }
    super::migration_transfer::admit_new_work(&app)?;
    let epoch = app.state::<super::desktop_lifecycle::Controller>().foreground_epoch()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = app.state::<super::migration_transfer::Gate>().begin_local_write()?;
        let folder = super::data_generation::folder(&app)?;
        let legacy = super::settings::store(&app)?.legacy_source().map_err(|_| COPY_ERROR)?;
        let record = store(&folder).get_between(&id, None, None)?.filter(|row| {
            row.generation == generation && row.role.rid == rid && row.role.server_id == server_id
        }).ok_or(COPY_ERROR)?;
        let accounts = nvshen_core::accounts::Store::new(folder.join("accounts-v1.json"));
        let prepared = nvshen_core::diagnostics::prepare_history_copy(
            &accounts, legacy.as_deref(), record,
        ).map_err(|_| COPY_ERROR)?;
        app.state::<super::desktop_lifecycle::Controller>().while_foreground(epoch, || {
            if super::data_generation::folder(&app)? != folder
                || super::settings::store(&app)?.legacy_source().map_err(|_| COPY_ERROR)? != legacy {
                return Err(COPY_ERROR.into());
            }
            prepared.current().map_err(|_| COPY_ERROR)?;
            Ok(prepared.rendered)
        })
    }).await.map_err(|_| COPY_ERROR)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvshen_core::{
        accounts::Binding,
        free_rewards::{Kind, Observation, ObservationState},
        history::{ManualDailyHistoryStep, Outcome, Verification},
        login::service::ManualDailyPhase,
    };

    #[test]
    fn history_copy_redacts_all_free_text_without_changing_original_result() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("legacy");
        std::fs::create_dir(&legacy).unwrap();
        std::fs::write(legacy.join("accounts_saved.json"), br#"{"fixture":"sample-history-private-words"}"#).unwrap();
        let accounts = nvshen_core::accounts::Store::new(dir.path().join("accounts-v1.json"));
        let mut row = Record::failed_attempt(
            &Binding { rid: 7, server_id: "ns_300".into(), name: "role sample-history-private-words".into() },
            vec!["mail".into()], "original sample-history-private-words".into(),
        );
        row.steps.push(ManualDailyHistoryStep {
            task: "dispatch".into(), phase: ManualDailyPhase::Pending, detail: "note sample-history-private-words".into(),
        });
        row.results.push(Outcome {
            task: "dispatch".into(), kind: Kind::Pending, done: 1, remaining_rewards: 2,
            detail: "result sample-history-private-words".into(),
            observations: vec![Observation {
                label: "label sample-history-private-words".into(),
                state: ObservationState::Pending,
                detail: "detail sample-history-private-words".into(),
            }],
        });
        row.verification.push(Verification {
            task: "dispatch".into(), write_result_unknown: true, mirror_finalization_pending: false,
        });
        let copied = nvshen_core::diagnostics::prepare_history_copy(&accounts, Some(&legacy), row.clone())
            .unwrap().rendered;
        assert_eq!(copied.id, row.id);
        assert_eq!(copied.remaining, row.remaining);
        assert_eq!(copied.results[0].done, 1);
        assert_eq!(copied.results[0].remaining_rewards, 2);
        assert!(copied.verification[0].write_result_unknown);
        assert_eq!(copied.role.name, "role [redacted]");
        assert_eq!(copied.stop_reason.as_deref(), Some("original [redacted]"));
        assert_eq!(copied.steps[0].detail, "note [redacted]");
        assert_eq!(copied.results[0].detail, "result [redacted]");
        assert_eq!(copied.results[0].observations[0].label, "label [redacted]");
        assert_eq!(copied.results[0].observations[0].detail, "detail [redacted]");
        assert!(row.results[0].detail.contains("sample-history-private-words"));
        assert!(!dir.path().join("accounts-v1.json").exists());
    }
}
