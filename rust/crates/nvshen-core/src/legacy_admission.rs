//! Read the original caretaker fence in place; never import it as empty or clear old pending writes.
#[path = "legacy_recruit.rs"]
pub(crate) mod recruit;
#[path="arena235_legacy.rs"]
pub(crate) mod arena235;
#[path="legacy_guildboss.rs"]
pub(crate) mod guildboss;
#[path="legacy_usegift.rs"]
pub(crate) mod usegift;
#[path="legacy_helper.rs"]
pub(crate) mod helper;
#[path="legacy_daily_v8.rs"]
pub(crate) mod daily_complete;
#[path="legacy_heaven.rs"]
pub(crate) mod heaven;
#[path="legacy_bossrealm.rs"]
pub(crate) mod bossrealm;
#[path="legacy_endless2.rs"]
pub(crate) mod endless2;
#[path="legacy_guildbox.rs"]
pub(crate) mod guildbox;
#[path="legacy_element.rs"]
pub(crate) mod element;
#[path="legacy_story_sweep.rs"]
pub(crate) mod story_sweep;
#[path="legacy_pyramid.rs"]
pub(crate) mod pyramid;
#[path="legacy_blackshop.rs"]
pub(crate) mod blackshop;
#[path = "legacy_stonedun.rs"]
pub(crate) mod stonedun;

use crate::care::runtime_store::legacy_reconcile::Applied;
use fs2::FileExt;
use serde::de::{self, DeserializeSeed, IgnoredAny, MapAccess, Visitor};
use serde_json::Value;
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Read},
    path::Path,
};

pub struct Guard {
    _file: File,
    folder: std::path::PathBuf,
    identity: String,
    projection: Option<Value>,
    stamp: StateStamp,
}

#[cfg(test)]
pub(crate) mod guildwar_box;
struct StateStamp {
    observed: Option<(u64, std::time::SystemTime)>,
    applied: Option<Box<Applied>>,
}

impl PartialEq for StateStamp {
    fn eq(&self, other: &Self) -> bool {
        self.observed == other.observed
    }
}

impl StateStamp {
    fn with_applied(mut self, proof: Option<Applied>) -> Self {
        self.applied = proof.map(Box::new);
        self
    }

    fn recheck_applied(&self) -> Result<(), String> {
        self.applied.as_deref().map_or(Ok(()), Applied::current)
    }
}

fn stamp(path: &Path) -> Result<StateStamp, String> {
    crate::accounts::no_redirect(path).map_err(|_| "旧版托管记录路径无效")?;
    let observed = match path.metadata() {
        Ok(value) => Some((
            value.len(),
            value.modified().map_err(|_| "旧版托管记录时间不可用")?,
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err("旧版托管记录无法读取".into()),
    };
    Ok(StateStamp { observed, applied: None })
}
struct Projection<'a> {
    identity: &'a str,
    part: u8,
}
pub(crate) mod hotel_date;
impl<'de> DeserializeSeed<'de> for Projection<'_> {
    type Value = Value;
    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}
impl<'de> Visitor<'de> for Projection<'_> {
    type Value = Value;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("caretaker object")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Value, M::Error> {
        let mut output = serde_json::Map::new();
        let mut count = 0usize;
        while let Some(key) = map.next_key::<String>()? {
            count += 1;
            if key.len() > 4096 || count > 100000 {
                return Err(de::Error::custom("caretaker map limit"));
            }
            let keep = match self.part {
                0 => ["schema", "enabled", "roles"].contains(&key.as_str()),
                1 => key == self.identity,
                _ => [
                    "daily_day",
                    "daily_state",
                    "goldtouch_state",
                    "maintenance_state",
                    "daily_blocked",
                    "daily_finalization_blocked",
                ]
                .contains(&key.as_str()),
            };
            if !keep {
                map.next_value::<IgnoredAny>()?;
                continue;
            }
            if output.contains_key(&key) {
                return Err(de::Error::custom("duplicate caretaker identity or fence"));
            }
            let value = if self.part == 0 && key == "roles" || self.part == 1 {
                map.next_value_seed(Projection {
                    identity: self.identity,
                    part: self.part + 1,
                })?
            } else {
                map.next_value::<Value>()?
            };
            output.insert(key, value);
        }
        Ok(Value::Object(output))
    }
}
fn read(path: &Path, identity: &str) -> Result<Option<Value>, String> {
    crate::accounts::no_redirect(path).map_err(|_| "旧版托管记录路径无效")?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("旧版托管记录无法读取，未启动奖励任务".into()),
    };
    let metadata = file.metadata().map_err(|_| "旧版托管记录无法读取")?;
    if !metadata.is_file() {
        return Err("旧版托管记录不是文件".into());
    }
    if metadata.len() > 512 * 1024 * 1024 {
        return Err("旧版托管记录过大".into());
    }
    let mut reader = BufReader::new(file.take(512 * 1024 * 1024 + 1));
    if reader
        .fill_buf()
        .map_err(|_| "旧版托管记录无法读取")?
        .starts_with(&[0xef, 0xbb, 0xbf])
    {
        reader.consume(3);
    }
    let mut deserializer = serde_json::Deserializer::from_reader(reader);
    let value = Projection { identity, part: 0 }
        .deserialize(&mut deserializer)
        .map_err(|_| "旧版托管记录损坏，原文件未重置")?;
    deserializer
        .end()
        .map_err(|_| "旧版托管记录截断或含尾随内容")?;
    let after = path.metadata().map_err(|_| "旧版托管记录已变化")?;
    if after.len() != metadata.len() || after.modified().ok() != metadata.modified().ok() {
        return Err("旧版托管记录在读取中变化，请重试".into());
    }
    Ok(Some(value))
}
fn read_reconciled(
    path: &Path,
    identity: &str,
    runtime_path: Option<&Path>,
) -> Result<(Option<Value>, Option<Applied>), String> {
    let projection = read(path, identity)?;
    let (Some(value), Some(runtime_path), Some(source)) = (
        projection.as_ref(),
        runtime_path,
        path.parent(),
    ) else {
        return Ok((projection, None));
    };
    let row = &value["roles"][identity];
    let daily = ["sign", "dailygift"].iter().any(|key| {
        row["daily_blocked"].get(*key).is_some_and(Value::is_string)
    });
    let maintenance = matches!(row["maintenance_state"].as_str(), Some("reserved" | "blocked"));
    if !daily && !maintenance {
        return Ok((projection, None));
    }

    // A missing or stale proof leaves the original fences in place.
    let reward_journal = runtime_path.with_file_name("free-rewards-v1.sqlite3");
    if let Ok(Some(applied)) = Applied::load(&reward_journal, source, identity) {
        let mut checked = value.clone();
        if applied.project(&mut checked).is_ok() && checked != *value {
            return Ok((Some(checked), Some(applied)));
        }
    }
    Ok((projection, None))
}
fn check(value: &Value, identity: &str, task: &str) -> Result<(), String> {
    if value["schema"].as_u64() != Some(1)
        || !value["enabled"].is_boolean()
        || !value["roles"].is_object()
    {
        return Err("旧版托管记录结构无效，未重置".into());
    }
    let Some(row) = value["roles"].get(identity) else {
        return Ok(());
    };
    let row = row.as_object().ok_or("旧版单号托管记录无效")?;
    for field in ["daily_state", "goldtouch_state"] {
        if let Some(value) = row.get(field) {
            if !matches!(value.as_str(), Some("" | "reserved" | "done" | "blocked")) {
                return Err("旧版任务状态未知，未自动重跑".into());
            }
        }
    }
    if ["hangji", "dispatch"].contains(&task) {
        if let Some(value) = row.get("maintenance_state") {
            if !matches!(value.as_str(), Some("" | "reserved" | "done" | "blocked")) {
                return Err("旧版派遣或挂机维护状态未知，未重复执行".into());
            }
            if matches!(value.as_str(), Some("reserved" | "blocked")) {
                return Err("旧版派遣或挂机仍有待核实操作，未重复执行".into());
            }
        }
    }
    if matches!(
        row.get("daily_state").and_then(Value::as_str),
        Some("reserved" | "blocked")
    ) || task == "goldtouch"
        && matches!(
            row.get("goldtouch_state").and_then(Value::as_str),
            Some("reserved" | "blocked")
        )
    {
        return Err("旧版有未确认的日常或点金操作，未重复执行".into());
    }
    if let Some(blocked) = row.get("daily_blocked") {
        let blocked = blocked.as_object().ok_or("旧版分项暂停记录无效")?;
        if blocked.values().any(|v| !v.is_string()) {
            return Err("旧版分项暂停原因无效".into());
        }
        let aliases: &[&str] = match task {
            "mainquest" | "dailytask" => &["mainquest", "dailytask", "actdaily"],
            "actbox" => &["actbox", "actchest", "actdaily"],
            "festival" => &["festival", "festivalclaim", "actclaim", "act_weekly", "act_biweekly", "act_daily", "act_perm", "act_other"],
            "festivalclaim" => &["festivalclaim", "actclaim", "starup", "act_weekly", "act_biweekly", "act_daily", "act_perm", "act_other"],
            _ => &[task],
        };
        if aliases.iter().any(|key| blocked.contains_key(*key)) {
            return Err("旧版此任务仍有待核实操作，未重复发送".into());
        }
    }
    if let Some(blocked) = row.get("daily_finalization_blocked") {
        if !blocked.is_boolean() {
            return Err("旧版日常收尾状态无效".into());
        }
        if blocked == true {
            return Err("旧版日常收尾尚未确认，未重复领奖".into());
        }
    }
    Ok(())
}
/// Public preflight has no source-create or sender capability. The original
/// mutation Guard below remains the only acquiring gameplay owner.
pub(crate) struct PreflightGuard {
    custody:crate::settings::recruit::ReadOnlyLegacyCustody,
    folder:std::path::PathBuf,identity:String,projection:Option<Value>,stamp:StateStamp,
}
impl PreflightGuard {
    pub(crate) fn capture(folder:&Path,identity:&str,task:&str)->Result<Self,String> {
        Self::capture_with_runtime(folder, identity, task, None)
    }
    pub(crate) fn capture_with_runtime(folder:&Path,identity:&str,task:&str,runtime_path:Option<&Path>)->Result<Self,String> {
        let custody=crate::settings::recruit::ReadOnlyLegacyCustody::capture(folder)?;
        let state=folder.join("unattended.json");let before=stamp(&state)?;let (projection, applied)=read_reconciled(&state,identity,runtime_path)?;
        if before!=stamp(&state)? {return Err("Legacy caretaker records changed during readonly preflight".into());}
        let value=Self {custody,folder:folder.into(),identity:identity.into(),projection,stamp:before.with_applied(applied)};value.check_task(identity,task)?;Ok(value)
    }
    pub(crate) fn check_task(&self,identity:&str,task:&str)->Result<(),String> {
        self.custody.current()?;
        if !crate::receipts::TASKS.contains(&task)&&!["actdaily","actchest","dispatch","dailytask","recruit","fastcombat","fx_fast","fx_fastcombat"].contains(&task) {return Err("Invalid original readonly reward task".into());}
        if self.identity!=identity||self.stamp!=stamp(&self.folder.join("unattended.json"))? {return Err("Original readonly caretaker identity or records changed".into());}
        self.stamp.recheck_applied()?;
        if let Some(value)=&self.projection {check(value,identity,task)?;}
        self.custody.current()
    }
    pub(crate) fn check_dispatch_claim_alias(&self,identity:&str)->Result<(),String> {
        self.check_task(identity,"dispatch")?;
        if let Some(value)=&self.projection {check(value,identity,"guildbox")?;}
        self.custody.current()
    }
}

impl Guard {
    pub fn acquire(folder: &Path, identity: &str, task: &str) -> Result<Self, String> {
        Self::acquire_with_lock(folder, identity, task, true)
    }
    pub(crate) fn acquire_actchain(
        original: &crate::settings::festivalclaim::Original,
        identity: &str,
        runtime_path: &Path,
    ) -> Result<Self, String> {
        let folder = original.source().ok_or("一条龙执行需要已保存的工作区或旧导入来源")?;
        let workspace = original.is_local_workspace();
        let guard = Self::acquire_with_runtime(folder, identity, "actchain", !workspace, Some(runtime_path))?;
        if workspace {
            let owner = crate::settings::recruit::LegacyCustody::capture(folder, &guard._file)?;
            original.check_workspace_owner(&owner)?;
        }
        Ok(guard)
    }
    pub(crate) fn acquire_scheduled_gold(
        original: &crate::settings::daily_complete::Original,
        identity: &str,
    ) -> Result<Self, String> {
        let folder = original.source().ok_or("周期点金缺少原任务资料来源")?;
        original.current()?;
        let guard = Self::acquire_with_lock(folder, identity, "goldtouch", !original.is_local_workspace())?;
        if original.is_local_workspace() {
            let owner = crate::settings::recruit::LegacyCustody::capture(folder, &guard._file)?;
            original.check_workspace_owner(&owner)?;
        }
        Ok(guard)
    }
    fn acquire_with_lock(folder: &Path, identity: &str, task: &str, create: bool) -> Result<Self, String> {
        Self::acquire_with_runtime(folder, identity, task, create, None)
    }
    pub(crate) fn acquire_with_runtime(
        folder: &Path,
        identity: &str,
        task: &str,
        create: bool,
        runtime_path: Option<&Path>,
    ) -> Result<Self, String> {
        if !crate::receipts::TASKS.contains(&task)
            && !["actchain", "actdaily", "actchest", "dispatch", "dailytask"].contains(&task)
        {
            return Err("奖励迁移项目无效".into());
        }
        crate::accounts::no_redirect(folder).map_err(|_| "旧版目录无效")?;
        if !folder.is_dir() {
            return Err("旧版目录不可用，请重新导入旧设置".into());
        }
        let lockpath = folder.join("unattended.lock");
        crate::accounts::no_redirect(&lockpath).map_err(|_| "旧版托管锁路径无效")?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(create)
            .truncate(false)
            .open(lockpath)
            .map_err(|_| "旧版托管锁不可用")?;
        // Rust only reads this file. Shared readers can run independent role leases;
        // the Python scheduler's exclusive byte lock still excludes every reader.
        FileExt::try_lock_shared(&file).map_err(|_| "旧版托管正在运行，未重复派发任务")?;
        let statepath = folder.join("unattended.json");
        let before = stamp(&statepath)?;
        let (projection, applied) = read_reconciled(&statepath, identity, runtime_path)?;
        if before != stamp(&statepath)? {
            return Err("旧版托管记录在读取中变化，请重试".into());
        }
        let guard = Self {
            _file: file,
            folder: folder.into(),
            identity: identity.into(),
            projection,
            stamp: before.with_applied(applied),
        };
        guard.check_task(identity, task)?;
        Ok(guard)
    }
    pub fn check_task(&self, identity: &str, task: &str) -> Result<(), String> {
        if !crate::receipts::TASKS.contains(&task)
            && !["actchain", "actdaily", "actchest", "dispatch", "dailytask"].contains(&task)
        {
            return Err("奖励迁移项目无效".into());
        }
        if self.identity != identity || self.stamp != stamp(&self.folder.join("unattended.json"))? {
            return Err("旧版账号或托管记录已变化，未继续任务".into());
        }
        self.stamp.recheck_applied()?;
        if let Some(value) = &self.projection {
            check(value, identity, task)?;
        }
        Ok(())
    }
}

pub(crate) struct FestivalGuard {
    legacy: Guard,
    workspace: Option<crate::settings::recruit::LegacyCustody>,
}

impl FestivalGuard {
    pub(crate) fn acquire(
        folder: &Path,
        identity: &str,
        task: &str,
        original: Option<&crate::settings::festivalclaim::Original>,
    ) -> Result<Self, String> {
        if let Some(original) = original {
            if !Self::workspace_task(task) || !original.is_local_workspace() || original.source() != Some(folder) {
                return Err("活动任务不属于本机工作区的领奖范围".into());
            }
            original.current()?;
        }
        let legacy = Guard::acquire_with_lock(folder, identity, task, original.is_none())?;
        let workspace = original.map(|original| {
            let owner = crate::settings::recruit::LegacyCustody::capture(folder, &legacy._file)?;
            original.check_workspace_owner(&owner)?;
            Ok::<_, String>(owner)
        }).transpose()?;
        let guard = Self { legacy, workspace };
        guard.check_task(identity, task)?;
        Ok(guard)
    }

    pub(crate) fn check_task(&self, identity: &str, task: &str) -> Result<(), String> {
        if let Some(owner) = &self.workspace {
            if !Self::workspace_task(task) {
                return Err("活动任务不属于本机工作区的领奖范围".into());
            }
            owner.current()?;
        }
        self.legacy.check_task(identity, task)
    }

    fn workspace_task(task: &str) -> bool {
        matches!(task, "festival" | "festivalclaim" | "ts" | "hangji")
    }
}

/// Retained old-state exclusion for every saved identity of one exact role.
/// This grants no action or sender; Journal aliases carry it to actual SQL/
/// OrdinaryWriteOwner socket-current checks rather than only task dispatch.
pub(crate) struct RewardAliasGuards {
    identities:std::collections::BTreeSet<String>,
    tasks:std::collections::BTreeSet<String>,
    guards:Vec<(String,Guard)>,
}
impl RewardAliasGuards {
    pub(crate) fn capture(folder:&Path,identities:std::collections::BTreeSet<String>,
        tasks:std::collections::BTreeSet<String>,runtime_path:Option<&Path>)->Result<std::sync::Arc<Self>,String>{
        let first=tasks.iter().next().ok_or("原免费任务没有需要持有的旧记录")?;
        if identities.is_empty()||identities.len()>1000{return Err("原免费角色别名范围无效".into());}
        let mut guards=Vec::new();
        for identity in &identities{guards.push((identity.clone(),Guard::acquire_with_runtime(folder,identity,first,true,runtime_path)?));}
        let held=std::sync::Arc::new(Self{identities,tasks,guards});held.current()?;Ok(held)
    }
    pub(crate) fn require_identities(&self,identities:&std::collections::BTreeSet<String>)->Result<(),String>{
        if &self.identities!=identities{return Err("旧免费记录别名不属于原保存角色".into());}Ok(())
    }
    pub(crate) fn check_task(&self,selected:&str,task:&str)->Result<(),String>{
        if !self.identities.contains(selected)||!self.tasks.contains(task)||self.guards.len()!=self.identities.len(){return Err("旧免费任务记录拥有者或任务范围变化".into());}
        for(identity,guard)in &self.guards{guard.check_task(identity,task)?;}Ok(())
    }
    pub(crate) fn current(&self)->Result<(),String>{
        if self.guards.len()!=self.identities.len(){return Err("旧免费角色别名记录缺失".into());}
        for(identity,guard)in &self.guards{
            if !self.identities.contains(identity){return Err("外来旧免费角色别名".into());}
            for task in &self.tasks{guard.check_task(identity,task)?;}
        }Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const ID: &str = "fixture";
    #[test]
    fn legacy_maintenance_scope_blocks_idle_and_dispatch_without_blocking_other_rewards() {
        for state in ["reserved", "blocked"] {
            let value = json!({"schema":1,"enabled":false,"roles":{(ID):{
                "daily_state":"done","maintenance_state":state,"maintenance_day":"2020-01-01"
            }}});
            for task in ["hangji", "dispatch"] {
                assert!(check(&value, ID, task).is_err(), "{state}:{task}");
            }
            for task in ["online", "ts", "homepet"] {
                assert!(check(&value, ID, task).is_ok(), "{state}:{task}");
            }
        }
        for state in [json!(""), json!("done")] {
            let value =
                json!({"schema":1,"enabled":false,"roles":{(ID):{"maintenance_state":state}}});
            assert!(check(&value, ID, "hangji").is_ok());
        }
        for bad in [json!(null), json!(true), json!(1), json!("unknown")] {
            let value =
                json!({"schema":1,"enabled":false,"roles":{(ID):{"maintenance_state":bad}}});
            assert!(check(&value, ID, "hangji").is_err());
            assert!(check(&value, ID, "dispatch").is_err());
        }
    }

    #[test]
    fn maintenance_projection_and_guard_keep_original_scope_across_restart() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("unattended.json");
        let raw = br#"{"schema":1,"enabled":false,"roles":{"fixture":{"daily_state":"done","maintenance_state":"blocked","history":[{"ignored":"history"}]}}}"#;
        std::fs::write(&path, raw).unwrap();
        let value = read(&path, ID).unwrap().unwrap();
        assert_eq!(value["roles"][ID]["maintenance_state"], "blocked");
        assert!(value["roles"][ID].get("history").is_none());
        for _ in 0..2 {
            assert!(Guard::acquire(folder.path(), ID, "hangji").is_err());
            assert!(Guard::acquire(folder.path(), ID, "dispatch")
                .err()
                .unwrap()
                .contains("派遣或挂机"));
            assert!(Guard::acquire(folder.path(), ID, "online").is_ok());
            assert_eq!(std::fs::read(&path).unwrap(), raw);
        }
    }
    #[test]
    fn absent_reconciliation_keeps_original_retry_exclusion() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("unattended.json");
        let runtime = folder.path().join("caretaker.protected");
        let raw = br#"{"schema":1,"enabled":false,"roles":{"fixture":{"daily_blocked":{"sign":"unknown","battlepass":"other unknown"},"maintenance_state":"blocked"}}}"#;
        std::fs::write(&path, raw).unwrap();
        std::fs::write(folder.path().join("unattended.lock"), b"").unwrap();
        for task in ["sign", "battlepass", "dispatch", "hangji"] {
            assert!(Guard::acquire_with_runtime(folder.path(), ID, task, false, Some(&runtime)).is_err(), "{task}");
        }
        assert!(PreflightGuard::capture_with_runtime(folder.path(), ID, "dispatch", Some(&runtime)).is_err());
        assert!(Guard::acquire_with_runtime(folder.path(), ID, "online", false, Some(&runtime)).is_ok());
        assert_eq!(std::fs::read(&path).unwrap(), raw);
        assert!(!runtime.exists());
    }
    #[test]
    fn large_history_is_streamed_but_duplicate_target_or_truncated_history_is_rejected() {
        use std::io::Write;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("unattended.json");
        let mut file = File::create(&path).unwrap();
        file.write_all(
            br#"{"schema":1,"enabled":false,"roles":{"fixture":{"daily_state":"done","history":["#,
        )
        .unwrap();
        for index in 0..300000 {
            if index > 0 {
                file.write_all(b",").unwrap();
            }
            file.write_all(br#"{"evidence":"synthetic-history-entry"}"#)
                .unwrap();
        }
        file.write_all(b"]}}}").unwrap();
        drop(file);
        let value = read(&path, ID).unwrap().unwrap();
        assert!(check(&value, ID, "online").is_ok());
        assert!(value["roles"][ID].get("history").is_none());
        assert!(serde_json::to_vec(&value).unwrap().len() < 200);
        for raw in [
            r#"{"schema":1,"enabled":false,"roles":{"fixture":{},"fixture":{}}}"#,
            r#"{"schema":1,"enabled":false,"roles":{"fixture":{"daily_state":"done","daily_state":"blocked"}}}"#,
            r#"{"schema":1,"enabled":false,"roles":{"fixture":{"history":[1,2"#,
        ] {
            std::fs::write(&path, raw).unwrap();
            assert!(read(&path, ID).is_err());
        }
    }
    #[test]
    fn pending_and_reserved_fences_survive_new_day_and_other_tasks_are_independent() {
        for field in ["daily_state", "goldtouch_state"] {
            for state in ["reserved", "blocked"] {
                let value = json!({"schema":1,"enabled":false,"roles":{(ID):{(field):state,"daily_day":"2020-01-01"}}});
                assert!(check(&value, ID, "goldtouch").is_err());
            }
        }
        let value = json!({"schema":1,"enabled":false,"roles":{(ID):{"daily_state":"done","daily_blocked":{"dailygift":"unknown"}}}});
        assert!(check(&value, ID, "dailygift").is_err());
        assert!(check(&value, ID, "online").is_ok());
    }
    #[test]
    fn daily_aliases_cannot_bypass_legacy_unknown_submissions_or_chest_claims() {
        for alias in ["mainquest", "dailytask", "actdaily"] {
            let value = json!({"schema":1,"enabled":false,"roles":{(ID):{
                "daily_state":"done","daily_blocked":{(alias):"unknown"}
            }}});
            assert!(check(&value, ID, "mainquest").is_err(), "{alias}");
            assert!(check(&value, ID, "online").is_ok());
        }
        for alias in ["actbox", "actchest", "actdaily"] {
            let value = json!({"schema":1,"enabled":false,"roles":{(ID):{
                "daily_state":"done","daily_blocked":{(alias):"unknown"}
            }}});
            assert!(check(&value, ID, "actbox").is_err(), "{alias}");
            assert!(check(&value, ID, "online").is_ok());
        }
        for alias in ["festival", "actclaim"] {
            let value = json!({"schema":1,"enabled":false,"roles":{(ID):{
                "daily_state":"done","daily_blocked":{(alias):"unknown"}
            }}});
            assert!(check(&value, ID, "festival").is_err());
            assert!(check(&value, ID, "online").is_ok());
        }
    }
    #[test]
    fn invalid_and_unknown_data_never_become_a_clear_fence() {
        for value in [
            json!({}),
            json!({"schema":1,"enabled":false,"roles":{(ID):{"daily_state":"unknown"}}}),
            json!({"schema":1,"enabled":false,"roles":{(ID):{"daily_blocked":[]}}}),
            json!({"schema":1,"enabled":false,"roles":{(ID):{"daily_finalization_blocked":true}}}),
        ] {
            assert!(check(&value, ID, "dailygift").is_err());
        }
    }
    #[test]
    fn guard_locks_existing_state_and_never_modifies_original_contents() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("unattended.json");
        let raw = br#"{"schema":1,"enabled":false,"roles":{}}"#;
        std::fs::write(&path, raw).unwrap();
        let guard = Guard::acquire(folder.path(), ID, "dailygift").unwrap();
        let another = Guard::acquire(folder.path(), "another-role", "dailygift").unwrap();
        let writer = OpenOptions::new()
            .read(true)
            .write(true)
            .open(folder.path().join("unattended.lock"))
            .unwrap();
        assert!(writer.try_lock_exclusive().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), raw);
        drop(guard);
        assert!(writer.try_lock_exclusive().is_err());
        drop(another);
        writer.try_lock_exclusive().unwrap();
        assert!(Guard::acquire(folder.path(), ID, "dailygift").is_err());
        FileExt::unlock(&writer).unwrap();
        assert!(Guard::acquire(folder.path(), ID, "dailygift").is_ok());
        std::fs::write(&path, b"{broken").unwrap();
        assert!(Guard::acquire(folder.path(), ID, "dailygift").is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"{broken");
    }
    #[cfg(windows)]
    #[test]
    fn shared_readers_still_exclude_the_original_python_byte_lock() {
        let folder = tempfile::tempdir().unwrap();
        let guard = Guard::acquire(folder.path(), ID, "dailygift").unwrap();
        let probe = || {
            std::process::Command::new("python")
                .args(["-c", "import msvcrt,sys\nwith open(sys.argv[1],'r+b') as f:\n try: msvcrt.locking(f.fileno(),msvcrt.LK_NBLCK,1)\n except OSError: sys.exit(42)\n sys.exit(0)"])
                .arg(folder.path().join("unattended.lock"))
                .output()
                .unwrap()
                .status
                .code()
        };
        assert_eq!(probe(), Some(42));
        drop(guard);
        assert_eq!(probe(), Some(0));
    }
}

// Append inside legacy_admission.rs. Existing reward admission remains unchanged.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum EconomicTask {
    Donation,
    EquipmentDaily,
    TowerFirstBuy,
}

impl EconomicTask {
    #[cfg(test)]
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Donation => "donate",
            Self::EquipmentDaily => "equipmake",
            Self::TowerFirstBuy => "tower",
        }
    }

    #[cfg(test)]
    pub(crate) fn legacy_key(key: &str) -> Option<Self> {
        match key {
            "donate" | "fx_guilddonate" => Some(Self::Donation),
            "equipmake" | "fx_equip" => Some(Self::EquipmentDaily),
            _ => None,
        }
    }

    fn fence_keys(self) -> &'static [&'static str] {
        match self {
            Self::Donation => &["donate", "fx_guilddonate"],
            Self::EquipmentDaily => &["equipmake", "fx_equip"],
            Self::TowerFirstBuy => &["tower", "fx_tower"],
        }
    }

    pub(crate) fn domain(self) -> crate::economic::Domain {
        match self {
            Self::Donation => crate::economic::Domain::Donation,
            Self::EquipmentDaily => crate::economic::Domain::EquipmentDaily,
            Self::TowerFirstBuy => crate::economic::Domain::TowerDaily,
        }
    }
}

fn check_economic_projection(
    value: &Value,
    identity: &str,
    task: EconomicTask,
) -> Result<(), String> {
    for key in task.fence_keys() {
        check(value, identity, key)?;
    }
    Ok(())
}

impl Guard {
    pub(crate) fn acquire_economic(
        folder: &Path,
        identity: &str,
        task: EconomicTask,
    ) -> Result<Self, String> {
        Self::acquire_economic_lock(folder, identity, task, true)
    }

    pub(crate) fn acquire_economic_workspace(
        folder: &Path,
        identity: &str,
        task: EconomicTask,
    ) -> Result<(Self, crate::settings::recruit::LegacyCustody), String> {
        let guard = Self::acquire_economic_lock(folder, identity, task, false)?;
        let owner = crate::settings::recruit::LegacyCustody::capture(folder, &guard._file)?;
        Ok((guard, owner))
    }

    fn acquire_economic_lock(
        folder: &Path,
        identity: &str,
        task: EconomicTask,
        create: bool,
    ) -> Result<Self, String> {
        crate::accounts::no_redirect(folder).map_err(|_| "Legacy folder is redirected")?;
        if !folder.is_dir() {
            return Err("The original legacy settings folder is unavailable".into());
        }
        let lockpath = folder.join("unattended.lock");
        crate::accounts::no_redirect(&lockpath).map_err(|_| "Legacy lock is redirected")?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(create)
            .truncate(false)
            .open(lockpath)
            .map_err(|_| "The original caretaker lock is unavailable")?;
        FileExt::try_lock_shared(&file)
            .map_err(|_| "The original caretaker still owns its exclusive lock")?;
        let statepath = folder.join("unattended.json");
        let before = stamp(&statepath)?;
        let projection = read(&statepath, identity)?;
        if before != stamp(&statepath)? {
            return Err("Legacy caretaker records changed during admission".into());
        }
        let guard = Self {
            _file: file,
            folder: folder.into(),
            identity: identity.into(),
            projection,
            stamp: before,
        };
        guard.check_economic(identity, task)?;
        Ok(guard)
    }

    pub(crate) fn check_economic(&self, identity: &str, task: EconomicTask) -> Result<(), String> {
        if self.identity != identity || self.stamp != stamp(&self.folder.join("unattended.json"))? {
            return Err("Legacy role identity or caretaker records changed".into());
        }
        self.stamp.recheck_applied()?;
        if let Some(value) = &self.projection {
            check_economic_projection(value, identity, task)?;
        }
        Ok(())
    }
}

pub(crate) mod dispatch_claim;
#[cfg(test)]
#[path = "legacy_admission_economic_tests.rs"]
mod economic_admission_tests;

pub(crate) mod quickbattle;

#[path = "pass_guard.rs"]
pub(crate) mod battlepass;

#[cfg(all(test,windows))]
mod readonly_source_preflight_compat_tests {
    use super::*;
    use std::fs;
    #[test]
    fn readonly_source_preflight_retains_absence_and_rejects_late_leaf_without_creation() {
        let root=tempfile::tempdir().unwrap();let guard=PreflightGuard::capture(root.path(),"fixture","dispatch").unwrap();
        guard.check_task("fixture","dispatch").unwrap();assert!(!root.path().join("unattended.lock").exists());
        fs::write(root.path().join("unattended.lock"),b"").unwrap();assert!(guard.check_task("fixture","dispatch").is_err());
        assert_eq!(fs::read(root.path().join("unattended.lock")).unwrap(),b"");
    }
    #[test]
    fn readonly_source_preflight_retains_present_full_lock_and_original_shared_exclusion() {
        let root=tempfile::tempdir().unwrap();let path=root.path().join("unattended.lock");fs::write(&path,b"original nonempty readonly lock").unwrap();
        let guard=PreflightGuard::capture(root.path(),"fixture","dispatch").unwrap();guard.check_dispatch_claim_alias("fixture").unwrap();
        let competing=OpenOptions::new().read(true).write(true).open(&path).unwrap();assert!(FileExt::try_lock_exclusive(&competing).is_err());
        drop(guard);FileExt::try_lock_exclusive(&competing).unwrap();FileExt::unlock(&competing).unwrap();assert_eq!(fs::read(path).unwrap(),b"original nonempty readonly lock");
    }
}

#[path="legacy_guildsecret.rs"]
pub(crate) mod guildsecret;
#[path="legacy_crossarena.rs"]pub(crate) mod crossarena;

#[path="legacy_arena_team.rs"]pub(crate) mod arena_team;
#[path="legacy_elitematch.rs"]pub(crate) mod elitematch;

#[path="legacy_guild_modes.rs"]pub(crate) mod guild_modes;
