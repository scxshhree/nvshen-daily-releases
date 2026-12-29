use crate::application_tools::{checked_directory, render_log_row, LogRow};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager, Window};

const PART_BYTES: usize = 2 * 1024 * 1024;
const PARTS: usize = 3;
const MAX_ROWS: usize = 32;
const WRITE_ERROR: &str = "会话日志自动保存失败，界面日志仍保留";
const HEADER: &[u8] = "时间\t操作\t结果\t详情\n".as_bytes();

#[derive(Default)]
pub struct Controller(Mutex<Option<SessionLog>>);

struct SessionLog {
    folder: PathBuf,
    prefix: String,
    next: u64,
    paths: VecDeque<PathBuf>,
    part: Option<File>,
    bytes: usize,
    limit: usize,
}

impl SessionLog {
    fn new(root: &Path, limit: usize) -> Result<Self, String> {
        if !root.is_absolute() { return Err(WRITE_ERROR.into()); }
        fs::create_dir_all(root).map_err(|_| WRITE_ERROR)?;
        checked_directory(root).map_err(|_| WRITE_ERROR)?;
        let folder = root.join("session-logs-v1");
        match fs::create_dir(&folder) {
            Ok(()) => (),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(_) => return Err(WRITE_ERROR.into()),
        }
        checked_directory(&folder).map_err(|_| WRITE_ERROR)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| WRITE_ERROR)?;
        let prefix = format!("gui_{}_{}_{}", now.as_secs(), std::process::id(), uuid::Uuid::new_v4());
        Ok(Self { folder, prefix, next: 0, paths: VecDeque::new(), part: None, bytes: 0, limit })
    }

    fn next_file(&mut self) -> Result<(), String> {
        if let Some(previous) = self.part.take() {
            previous.sync_data().map_err(|_| WRITE_ERROR)?;
        }
        checked_directory(&self.folder).map_err(|_| WRITE_ERROR)?;
        let path = self.folder.join(format!("{}_{:04}.log", self.prefix, self.next));
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(|_| WRITE_ERROR)?;
        self.next += 1;
        self.paths.push_back(path);
        while self.paths.len() > PARTS {
            fs::remove_file(self.paths.front().unwrap()).map_err(|_| WRITE_ERROR)?;
            self.paths.pop_front();
        }
        file.write_all(HEADER).map_err(|_| WRITE_ERROR)?;
        self.part = Some(file);
        self.bytes = HEADER.len();
        Ok(())
    }

    fn append(&mut self, lines: &[String]) -> Result<(), String> {
        for line in lines {
            if line.len() > self.limit - HEADER.len() { return Err(WRITE_ERROR.into()); }
            if self.part.is_none() || self.bytes + line.len() > self.limit {
                self.next_file()?;
            }
            let file = self.part.as_mut().unwrap();
            // Charge the write before attempting it: a short write still consumes space.
            self.bytes += line.len();
            file.write_all(line.as_bytes()).map_err(|_| WRITE_ERROR)?;
        }
        Ok(())
    }
}

fn append_rows(app: &AppHandle, rows: &[LogRow]) -> Result<(), String> {
    if rows.is_empty() || rows.len() > MAX_ROWS { return Err(WRITE_ERROR.into()); }
    let root = crate::data_generation::root(app).map_err(|_| WRITE_ERROR)?;
    let accounts = crate::accounts::store(app).map_err(|_| WRITE_ERROR)?;
    let legacy = crate::settings::store(app).and_then(|s| s.legacy_source()).map_err(|_| WRITE_ERROR)?;
    let lines = nvshen_core::diagnostics::redact_session_rows(&accounts, legacy.as_deref(), |redact| {
        rows.iter().map(|row| render_log_row(row, &mut *redact)).collect::<Result<Vec<_>, _>>()
    }).map_err(|_| WRITE_ERROR)??;
    let controller = app.state::<Controller>();
    let mut sink = controller.0.lock().map_err(|_| WRITE_ERROR)?;
    if sink.is_none() { *sink = Some(SessionLog::new(&root, PART_BYTES)?); }
    sink.as_mut().unwrap().append(&lines)
}

#[tauri::command]
pub async fn append_session_log(window: Window, app: AppHandle, rows: Vec<LogRow>) -> Result<(), String> {
    crate::settings_backup::main_window(&window)?;
    tauri::async_runtime::spawn_blocking(move || append_rows(&app, &rows)).await.map_err(|_| WRITE_ERROR)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn session_log_auto_rotates_only_its_own_files_and_preserves_whole_rows() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let mut sink = SessionLog::new(root, HEADER.len() + 14).unwrap();
        let settings = root.join("settings-v1.protected");
        fs::write(&settings, b"fixture settings").unwrap();
        let other_log = sink.folder.join("gui_older.log");
        fs::write(&other_log, b"a previous session").unwrap();
        let lines = (0..8).map(|i| format!("line-{i}\n")).collect::<Vec<_>>();
        sink.append(&lines).unwrap();
        assert_eq!(sink.paths.len(), 3);
        assert_eq!(fs::read_dir(&sink.folder).unwrap().count(), 4);
        for (part, rows) in sink.paths.iter().zip(lines[2..].chunks_exact(2)) {
            assert_eq!(fs::read(part).unwrap(), [HEADER, rows.concat().as_bytes()].concat());
        }
        assert_eq!(fs::read(settings).unwrap(), b"fixture settings");
        assert_eq!(fs::read(other_log).unwrap(), b"a previous session");
    }

    #[test]
    fn session_log_auto_uses_native_credential_redaction_before_writing() {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join("legacy");
        fs::create_dir(&legacy).unwrap();
        fs::write(legacy.join("accounts_saved.json"), br#"{"fixture":"not-for-logging"}"#).unwrap();
        let store = nvshen_core::accounts::Store::new(root.path().join("accounts-v1.json"));
        let row = serde_json::from_value::<LogRow>(json!({
            "time":"01:02:03","name":"核验","state":"warning",
            "detail":"普通结果 not-for-logging\n下一步 pwd=omit-this"
        })).unwrap();
        let line = nvshen_core::diagnostics::redact_session_rows(&store, Some(&legacy), |redact| {
            render_log_row(&row, redact)
        }).unwrap().unwrap();
        let mut sink = SessionLog::new(root.path(), PART_BYTES).unwrap();
        sink.append(&[line]).unwrap();
        let log = fs::read_to_string(sink.paths.front().unwrap()).unwrap();
        assert!(log.contains("普通结果 [redacted] 下一步 pwd=[redacted]"), "{log}");
        assert_eq!(log.lines().count(), 2);
        assert!(!log.contains("not-for-logging")&&!log.contains("omit-this"));
        assert!(!root.path().join("accounts-v1.json").exists());
    }
}
