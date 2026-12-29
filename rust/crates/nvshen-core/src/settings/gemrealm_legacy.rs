use super::source_files::SourceFile;
use super::*;
use std::collections::BTreeSet;
use std::io::Write;

pub(crate) fn publish_auto_claim(
    folder: &Path, account: &str, role: &crate::login::gateway::Role,
    page: u32, hole: u32, occupied_at: u32,
) -> Result<()> {
    let fail = || "宝石坑位已确认，认领记录未保存".to_owned();
    if account.is_empty() || role.name.is_empty() || occupied_at == 0
        || !crate::login::directory::valid_server_id(&role.server_id)
        || !(1..=5).contains(&page) || !(1..=16).contains(&hole)
    {
        return Err(fail());
    }
    crate::login::legacy_process::ensure_absent()?;
    let directory = source_files::Directory::capture(folder).map_err(|_| fail())?;
    let path = folder.join("gem_claims.json");
    let lock_path = folder.join("gem_claims.lock");
    no_redirect(&lock_path).map_err(|_| fail())?;
    let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(&lock_path).map_err(|_| fail())?;
    fs2::FileExt::try_lock_exclusive(&lock).map_err(|_| fail())?;
    publication::check_clear(&path)?;
    let existing = SourceFile::capture(&path, MAX_BYTES as u64).map_err(|_| fail())?;
    let mut claims = match &existing {
        Some(file) => source_files::object(file.raw())?.as_object().cloned().ok_or_else(fail)?,
        None => serde_json::Map::new(),
    };
    let group = crate::gemrealm::auto::server_group(&role.server_id);
    let key = format!("{group}@{page},{hole}");
    if let Some(previous) = claims.get(&key) {
        let ts = previous["ts"].as_f64().filter(|ts| ts.is_finite() && *ts > 0.0).ok_or_else(fail)?;
        if ts > f64::from(occupied_at) && previous["account"] != account {
            return Err(fail());
        }
        if previous["account"] == account && previous["name"] == role.name
            && previous["srv_group"] == group && ts >= f64::from(occupied_at)
        {
            return Ok(());
        }
        if ts >= f64::from(occupied_at) {
            return Err(fail());
        }
    }
    if existing.as_ref().is_some_and(|file| file.diagnostic_raw().is_err()) {
        return Err(fail());
    }
    let row = claims.entry(key).or_insert_with(|| json!({})).as_object_mut().ok_or_else(fail)?;
    row.insert("account".into(), json!(account));
    row.insert("name".into(), json!(role.name));
    row.insert("srv_group".into(), json!(group));
    row.insert("ts".into(), json!(occupied_at));
    let bytes = serde_json::to_vec_pretty(&claims).map_err(|_| fail())?;
    if bytes.len() > MAX_BYTES {
        return Err(fail());
    }
    let mut temp = tempfile::NamedTempFile::new_in(folder).map_err(|_| fail())?;
    temp.write_all(&bytes).map_err(|_| fail())?;
    temp.as_file().sync_all().map_err(|_| fail())?;
    directory.recheck().map_err(|_| fail())?;
    source_files::recheck_file(&path, existing.as_ref()).map_err(|_| fail())?;
    publication::check_clear(&path)?;
    crate::login::legacy_process::ensure_absent()?;
    directory.recheck().map_err(|_| fail())?;
    source_files::recheck_file(&path, existing.as_ref()).map_err(|_| fail())?;
    if existing.is_some() {
        let staged = temp.into_temp_path();
        drop(existing);
        crate::stargod::receipts::replace(&staged, &path).map_err(|error| format!("{}：{error}", fail()))?;
    } else {
        temp.persist_noclobber(&path).map_err(|_| fail())?;
    }
    Ok(())
}

pub(crate) fn auto_claims(folder: &Path, server: &str, now: u32) -> Result<BTreeSet<(u32, u32)>> {
    let path = folder.join("gem_claims.json");
    let Some(file) = SourceFile::capture(&path, MAX_BYTES as u64).map_err(|e| e.to_string())? else {
        return Ok(BTreeSet::new());
    };
    let value = source_files::object(file.raw())?;
    let claims = active_auto_claims(&value, server, now)?;
    file.recheck().map_err(|e| e.to_string())?;
    Ok(claims)
}

fn active_auto_claims(value: &Value, server: &str, now: u32) -> Result<BTreeSet<(u32, u32)>> {
    let group = crate::gemrealm::auto::server_group(server);
    let mut out = BTreeSet::new();
    let bad = || "原宝石坑位认领记录格式无效".to_owned();
    for (key, row) in value.as_object().ok_or_else(bad)? {
        let Some((scope, position)) = key.split_once('@') else { continue };
        if scope != group {
            continue;
        }
        let (page, hole) = position.split_once(',').ok_or_else(bad)?;
        let page = page.parse::<u32>().map_err(|_| bad())?;
        let hole = hole.parse::<u32>().map_err(|_| bad())?;
        if !(1..=5).contains(&page) || !(1..=16).contains(&hole) {
            return Err(bad());
        }
        let ts = row["ts"].as_f64().filter(|ts| ts.is_finite() && *ts > 0.0).ok_or_else(bad)?;
        if f64::from(now) - ts <= 8.0 * 3600.0 {
            out.insert((page, hole));
        }
    }
    Ok(out)
}

#[cfg(test)]
#[test]
fn gemrealm_auto_claims_exclude_only_active_group_slots() {
    let values = json!({
        "ns_471-480@1,1":{"ts":36000.5}, "ns_471-480@1,2":{"ts":2500},
        "ns_464@2,1":{"ts":35000}, "ns_471@3,1":{"ts":35000}, "4,1":{"ts":35000}
    });
    assert_eq!(active_auto_claims(&values, "ns_472", 37000).unwrap(), BTreeSet::from([(1, 1)]));
    assert_eq!(active_auto_claims(&values, "ns_464", 37000).unwrap(), BTreeSet::from([(2, 1)]));
    assert!(active_auto_claims(&json!({"ns_464@6,1":{"ts":1}}), "ns_464", 2).is_err());
}

#[cfg(test)]
#[test]
fn gemrealm_auto_claims_preserve_unrelated_rows_and_refuse_newer_conflicts() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("gem_claims.json");
    let original = json!({
        "ns_464@1,1":{"account":"other","name":"Other","ts":36_100,"opaque":[1,2]},
        "ns_471-480@2,3":{"account":"previous","ts":35_000,"opaque":false}
    });
    fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
    let role = crate::login::gateway::Role { rid: 7, server_id: "ns_472".into(), name: "Fixture".into(), level: 80 };
    let folder = root.path().canonicalize().unwrap();
    publish_auto_claim(&folder, "fixture", &role, 2, 3, 36_000).unwrap();
    let bytes = fs::read(&path).unwrap();
    let merged: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(merged["ns_464@1,1"], original["ns_464@1,1"]);
    assert_eq!(merged["ns_471-480@2,3"], json!({"account":"fixture","name":"Fixture","srv_group":"ns_471-480","ts":36_000,"opaque":false}));
    assert!(publish_auto_claim(&folder, "else", &role, 2, 3, 35_000).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

pub(crate) struct Legacy {
    folder: PathBuf,
    path: PathBuf,
    file: Option<SourceFile>,
    lock: OwnedLock,
    role: crate::login::gateway::Role,
    value: Value,
}
struct OwnedLock {
    file: Option<std::fs::File>,
    path: PathBuf,
    mark: Option<SourceFile>,
}
impl Drop for OwnedLock {
    fn drop(&mut self) {
        self.file.take();
        if self
            .mark
            .as_ref()
            .is_some_and(|mark| mark.recheck().is_ok())
        {
            self.mark.take();
            let _ = std::fs::remove_file(&self.path);
        }
    }
}
impl Legacy {
    pub(crate) fn capture(folder: &Path, role: &crate::login::gateway::Role) -> Result<Self> {
        let key = crate::legacy_giftcode::role_digest(role.rid, &role.server_id)?;
        let dir = folder.join("gem_care_receipts");
        crate::accounts::no_redirect(&dir).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("{key}.json"));
        let lock_path = path.with_extension("lock");
        crate::accounts::no_redirect(&lock_path).map_err(|e| e.to_string())?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&lock_path)
            .map_err(|_| "原宝石托管仍占用此角色")?;
        let mut lock = OwnedLock {
            file: Some(lock),
            path: lock_path.clone(),
            mark: None,
        };
        lock.mark = SourceFile::capture(&lock_path, 4096).map_err(|e| e.to_string())?;
        let file = SourceFile::capture(&path, MAX_BYTES as u64).map_err(|e| e.to_string())?;
        let value = if let Some(f) = &file {
            serde_json::from_slice(f.raw()).map_err(|_| "宝石托管收据格式无效")?
        } else {
            json!({"schema":1,"role":[role.rid,role.server_id],"pending":null,"losses":[]})
        };
        if value["schema"] != 1
            || value["role"] != json!([role.rid, role.server_id])
            || !value["pending"].is_null()
            || !value["losses"].is_array()
        {
            return Err("宝石托管旧尝试待核实，未重置或重发".into());
        }
        let out = Self {
            folder: folder.into(),
            path,
            file,
            lock,
            role: role.clone(),
            value,
        };
        out.current()?;
        Ok(out)
    }
    pub(crate) fn current(&self) -> Result<()> {
        crate::accounts::no_redirect(&self.folder).map_err(|e| e.to_string())?;
        crate::accounts::no_redirect(&self.lock.path).map_err(|e| e.to_string())?;
        if !self.lock.path.is_file() {
            return Err("宝石托管原角色锁已变化".into());
        }
        self.lock
            .mark
            .as_ref()
            .ok_or("宝石托管原角色锁未确认")?
            .recheck()
            .map_err(|e| e.to_string())?;
        super::source_files::recheck_file(&self.path, self.file.as_ref()).map_err(|e| e.to_string())
    }
    pub(crate) fn losses(&self, day: i64) -> Result<BTreeSet<(u32, u32, u32)>> {
        self.current()?;
        let mut out = BTreeSet::new();
        for row in self.value["losses"]
            .as_array()
            .ok_or("原宝石失败记录无效")?
        {
            if row.as_object().is_none_or(|m| m.len() != 4)
                || ["day", "rid", "page", "hole"]
                    .iter()
                    .any(|k| row[*k].as_u64().is_none())
            {
                return Err("原宝石失败记录无效".into());
            }
            if row["day"] == day {
                out.insert((
                    crate::gemrealm::n(row, "rid")?,
                    crate::gemrealm::n(row, "page")?,
                    crate::gemrealm::n(row, "hole")?,
                ));
            }
        }
        Ok(out)
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"role":[self.role.rid,self.role.server_id],"path":self.path,"raw":self.file.as_ref().map(|f|f.raw()),"value":self.value})
    }
}
