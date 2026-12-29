//! Original Python once-weekly receipt. Native durable rows remain authoritative on unknown writes.
use super::*;
fn no_redirect(path: &std::path::Path) -> Result<()> {
    crate::accounts::no_redirect(path).map_err(|_| bad())
}
use chrono::Datelike;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
struct WeeklyLock {
    path: PathBuf,
    file: Option<File>,
}
impl Drop for WeeklyLock {
    fn drop(&mut self) {
        self.file.take();
        let _ = fs::remove_file(&self.path);
    }
}
pub(crate) struct Weekly {
    path: PathBuf,
    lock: Option<WeeklyLock>,
    raw: Option<Vec<u8>>,
    value: Value,
    week: String,
    identity: String,
}
fn ascii_json(value: &str) -> Result<String> {
    let s = serde_json::to_string(value).map_err(|_| bad())?;
    let mut out = String::new();
    for ch in s.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut units = [0u16; 2];
            for unit in ch.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    Ok(out)
}
impl Weekly {
    pub(crate) fn capture(folder: &Path, role: &Role, day: i64, write: bool) -> Result<Self> {
        let identity = format!("[{}, {}]", role.rid, ascii_json(&role.server_id)?);
        let name = format!("{:x}", Sha256::digest(identity.as_bytes()));
        let directory = folder.join("mall_receipts");
        no_redirect(&directory)?;
        if write {
            fs::create_dir_all(&directory).map_err(|_| bad())?;
            no_redirect(&directory)?;
        }
        let date = chrono::DateTime::from_timestamp(day.checked_mul(86400).ok_or_else(bad)?, 0)
            .ok_or_else(bad)?
            .date_naive();
        let monday =
            date - chrono::Duration::days(i64::from(date.weekday().num_days_from_monday()));
        let week = monday.format("%Y-%m-%d").to_string();
        let path = directory.join(format!("{name}.json"));
        no_redirect(&path)?;
        let lock = if write {
            let lock = path.with_extension("lock");
            no_redirect(&lock)?;
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock)
                .map_err(|_| "竞技商店另一个购买任务尚未释放".to_owned())?;
            Some(WeeklyLock {
                path: lock,
                file: Some(file),
            })
        } else {
            None
        };
        let raw = match fs::read(&path) {
            Ok(v) => Some(v),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(bad()),
        };
        let mut value = raw
            .as_ref()
            .map(|v| serde_json::from_slice::<Value>(v).map_err(|_| bad()))
            .transpose()?
            .unwrap_or_else(
                || json!({"schema":1,"identity":identity,"week":week,"count":0,"pending":false}),
            );
        if value["schema"] != 1
            || value["identity"] != identity
            || value["week"].as_str().is_none()
            || value["count"].as_u64().is_none_or(|n| n > 1)
            || !value["pending"].is_boolean()
        {
            return Err(bad());
        }
        if value["pending"] == true {
            return Err("竞技商店有历史未确认购买，未重复运行".into());
        }
        if value["week"] != week {
            value["week"] = json!(week);
            value["count"] = json!(0);
        }
        let out = Self {
            path,
            lock,
            raw,
            value,
            week,
            identity,
        };
        out.current()?;
        Ok(out)
    }
    pub(crate) fn current(&self) -> Result<()> {
        no_redirect(self.path.parent().ok_or_else(bad)?)?;
        no_redirect(&self.path)?;
        let raw = match fs::read(&self.path) {
            Ok(v) => Some(v),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(bad()),
        };
        if raw != self.raw {
            return Err(bad());
        }
        if let Some(lock) = &self.lock {
            no_redirect(&lock.path)?;
            if !lock.path.is_file() {
                return Err(bad());
            }
        }
        Ok(())
    }
    pub(crate) fn count(&self) -> Result<u32> {
        self.current()?;
        n(&self.value, "count")
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"path":self.path,"raw":self.raw,"value":self.value,"week":self.week,"identity":self.identity})
    }
    fn write(&mut self) -> Result<()> {
        if self.lock.is_none() {
            return Err(bad());
        }
        self.current()?;
        let temporary = self.path.with_extension("tmp");
        no_redirect(&temporary)?;
        let raw = serde_json::to_vec_pretty(&self.value).map_err(|_| bad())?;
        let mut output = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)
            .map_err(|_| bad())?;
        output.write_all(&raw).map_err(|_| bad())?;
        output.sync_all().map_err(|_| bad())?;
        drop(output);
        self.current()?;
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Storage::FileSystem::{
                MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
            };
            let a = temporary
                .as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect::<Vec<_>>();
            let b = self
                .path
                .as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect::<Vec<_>>();
            if unsafe {
                MoveFileExW(
                    a.as_ptr(),
                    b.as_ptr(),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            } == 0
            {
                return Err(bad());
            }
        }
        #[cfg(not(windows))]
        fs::rename(&temporary, &self.path).map_err(|_| bad())?;
        self.raw = Some(raw);
        self.current()
    }
    pub(crate) fn publish(&mut self) -> Result<()> {
        if self.count()? != 0 || self.value["pending"] == true {
            return Err(bad());
        }
        self.value["pending"] = json!(true);
        self.write()
    }
    pub(crate) fn clear(&mut self, confirmed: bool) -> Result<()> {
        self.current()?;
        if self.value["pending"] != true {
            return Ok(());
        }
        self.value["pending"] = json!(false);
        if confirmed {
            self.value["count"] = json!(1);
        }
        self.write()
    }
}
pub(crate) fn replay(evidence: &Value, folder: &Path, role: &Role, day: i64) -> Result<u32> {
    let identity = format!("[{}, {}]", role.rid, ascii_json(&role.server_id)?);
    let digest = format!("{:x}", Sha256::digest(identity.as_bytes()));
    let date = chrono::DateTime::from_timestamp(day.checked_mul(86400).ok_or_else(bad)?, 0)
        .ok_or_else(bad)?
        .date_naive();
    let week = (date - chrono::Duration::days(i64::from(date.weekday().num_days_from_monday())))
        .format("%Y-%m-%d")
        .to_string();
    let leaf=format!("{digest}.json");
    let path=crate::migration_lineage::historical_join(folder,&["mall_receipts",&leaf]).ok_or_else(bad)?;
    if evidence["path"] != json!(path)
        || evidence["identity"] != identity
        || evidence["week"] != week
        || evidence.as_object().is_none_or(|m| m.len() != 5)
    {
        return Err(bad());
    }
    let mut value = if evidence["raw"].is_null() {
        json!({"schema":1,"identity":identity,"week":week,"count":0,"pending":false})
    } else {
        let raw: Vec<u8> = serde_json::from_value(evidence["raw"].clone()).map_err(|_| bad())?;
        serde_json::from_slice::<Value>(&raw).map_err(|_| bad())?
    };
    if value["schema"] != 1
        || value["identity"] != identity
        || value["week"].as_str().is_none()
        || value["count"].as_u64().is_none_or(|n| n > 1)
        || value["pending"] != false
    {
        return Err(bad());
    }
    if value["week"] != week {
        value["week"] = json!(week);
        value["count"] = json!(0);
    }
    if value != evidence["value"] {
        return Err(bad());
    }
    n(&value, "count")
}
