//! Public display/input DTOs. Window, Grant, Plan, paths and wire authority stay private.
use super::{
    access::{Grant, Window},
    domain::{self, Plan},
    receipts::{Receipt, Status},
};
use crate::{
    login::service::{
        stargod_service::{StargodAction, StargodOutput},
        LoginService,
    },
    settings,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex as SyncMutex},
};
use tokio::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

type Result<T> = std::result::Result<T, String>;
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub handle: String,
    pub unlocked: bool,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Input {
    pub partner: u32,
    pub rows: [[u32; 2]; 4],
    pub release: bool,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub preview_id: String,
    pub partner: u32,
    pub layout: Vec<[u32; 2]>,
    pub displaced: Vec<[u32; 2]>,
    pub temporary: Vec<[u32; 2]>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Partner {
    pub partner_id: u32,
    pub star: u8,
    pub power: u64,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fish {
    pub fish_id: u16,
    pub name: String,
    pub career_type: u8,
    pub star: u8,
    pub capacity: u8,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Equipment {
    pub partner_id: u32,
    pub ordinary: Vec<[u32; 2]>,
    pub extension: Vec<[u32; 2]>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedReceipt {
    pub id: String,
    pub status: String,
    pub partner: u32,
    pub combination: Vec<[u32; 2]>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub partners: Vec<Partner>,
    pub fish: Vec<Fish>,
    pub equipment: Vec<Equipment>,
    pub receipts: Vec<SavedReceipt>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    pub receipt_id: String,
}

struct Paths {
    source: PathBuf,
    rule: settings::stargod_paths::RuleSource,
    receipts: PathBuf,
    revision: Option<String>,
    settings_source: crate::settings::account_source::Custody,
}
impl Paths {
    fn resolve(store: &settings::Store, revision: Option<&str>) -> Result<Self> {
        let (settings, source) = store.task_admission(revision)?;
        let source = source.ok_or("请先建立本机工作区或导入旧版设置")?;
        crate::accounts::no_redirect(&source).map_err(|_| "星神原数据目录不可用")?;
        let settings_source = store.stargod_source_custody(settings.revision.as_deref())?;
        Ok(Self {
            rule: settings::stargod_paths::RuleSource::capture(&source)?,
            receipts: source.join("stargod_equipment_receipts"),
            source,
            revision: settings.revision,
            settings_source,
        })
    }
    fn current(&self, store: &settings::Store) -> Result<()> {
        self.settings_source.check_current()?;
        let (settings, source) = store.task_admission(self.revision.as_deref())?;
        if settings.revision != self.revision || source.as_ref() != Some(&self.source) {
            return Err("星神穿戴原设置或数据目录已变化，请重新打开".into());
        }
        self.rule.check_current()
    }
}
struct Entry {
    owner: String,
    window: Window,
    paths: Paths,
    grant: Mutex<Option<Grant>>,
    operation: Mutex<()>,
    preview: SyncMutex<Option<(String, Plan)>>,
}
struct OpenReservation { owner:String, stamp:uuid::Uuid }
#[derive(Default)]
pub struct Controller {
    windows: Mutex<HashMap<String, Arc<Entry>>>,
    owners: SyncMutex<HashMap<String, uuid::Uuid>>,
    closing: AtomicBool,
    power_paused:AtomicBool,
}
impl Controller {
    async fn reserve_open(&self,owner:&str)->Result<OpenReservation> {
        let mut windows=self.windows.lock().await;
        if self.closing.load(Ordering::SeqCst)||self.power_paused.load(Ordering::SeqCst) {return Err("星神穿戴暂停或正在退出收尾".into());}
        let mut owners=self.owners.lock().map_err(|_| "星神窗口代次不可用")?;
        if owners.len()>=256&&!owners.contains_key(owner) {return Err("星神窗口代次数量已满".into());}
        let stamp=uuid::Uuid::new_v4();owners.insert(owner.into(),stamp);
        windows.retain(|_,entry|{if entry.owner==owner {entry.window.cancel();false}else{true}});
        Ok(OpenReservation{owner:owner.into(),stamp})
    }
    fn reservation_current(&self,reservation:&OpenReservation)->bool {
        !self.closing.load(Ordering::SeqCst)&&!self.power_paused.load(Ordering::SeqCst)
            &&self.owners.lock().ok().and_then(|owners|owners.get(&reservation.owner).copied())==Some(reservation.stamp)
    }
    pub async fn open(
        &self,
        service: &LoginService,
        store: &settings::Store,
        owner: &str,
        revision: Option<&str>,
    ) -> Result<Opened> {
        if owner.is_empty() || owner.len() > 256 {
            return Err("星神穿戴窗口身份无效".into());
        }
        let reservation=self.reserve_open(owner).await?;
        let paths = Paths::resolve(store, revision)?;
        let window = service.open_stargod_window().await?;
        service.stargod_window_current(&window).await?;
        let entry = Arc::new(Entry {
            owner: owner.into(),
            window,
            paths,
            grant: Mutex::new(None),
            operation: Mutex::new(()),
            preview: SyncMutex::new(None),
        });
        let handle = uuid::Uuid::new_v4().to_string();
        let mut windows = self.windows.lock().await;
        if !self.reservation_current(&reservation) {
            entry.window.cancel();return Err("星神穿戴打开已取消或被更新窗口取代".into());
        }
        let old: Vec<_> = windows
            .iter()
            .filter(|(_, entry)| entry.owner == owner)
            .map(|(id, _)| id.clone())
            .collect();
        for id in old {
            if let Some(entry) = windows.remove(&id) {
                entry.window.cancel();
            }
        }
        if windows.len() >= 16 {
            return Err("星神穿戴窗口数量已满".into());
        }
        windows.insert(handle.clone(), entry);
        Ok(Opened {
            handle,
            unlocked: false,
        })
    }
    async fn entry(&self, owner: &str, handle: &str) -> Result<Arc<Entry>> {
        if self.closing.load(Ordering::SeqCst)||self.power_paused.load(Ordering::SeqCst) {return Err("星神穿戴暂停或正在退出收尾".into());}
        if uuid::Uuid::parse_str(handle).is_err() {
            return Err("星神穿戴窗口已关闭".into());
        }
        self.windows
            .lock()
            .await
            .get(handle)
            .filter(|entry| entry.owner == owner)
            .cloned()
            .ok_or("星神穿戴窗口已关闭".into())
    }
    async fn check(entry: &Entry, service: &LoginService, store: &settings::Store) -> Result<()> {
        entry.paths.current(store)?;
        service.stargod_window_current(&entry.window).await
    }
    pub async fn unlock(
        &self,
        service: &LoginService,
        store: &settings::Store,
        owner: &str,
        handle: &str,
        password: String,
    ) -> Result<()> {
        let mut password = zeroize::Zeroizing::new(password);
        let entry = self.entry(owner, handle).await?;
        let _operation = entry
            .operation
            .try_lock()
            .map_err(|_| "星神穿戴正在处理，请稍后")?;
        Self::check(&entry, service, store).await?;
        *entry.grant.lock().await = None;
        *entry.preview.lock().map_err(|_| "星神预览不可用")? = None;
        let grant = entry
            .window
            .verify(std::mem::take(&mut *password))
            .await
            .map_err(|e| e.to_string())?;
        self.commit_grant(&entry, service, store, owner, handle, grant)
            .await
    }
    async fn commit_grant(
        &self,
        entry: &Entry,
        service: &LoginService,
        store: &settings::Store,
        owner: &str,
        handle: &str,
        grant: Grant,
    ) -> Result<()> {
        // Late completion cannot authorize another role, connection, closed or replaced window.
        let current = self.entry(owner, handle).await?;
        if !std::ptr::eq(current.as_ref(), entry) {
            return Err("星神穿戴窗口已替换".into());
        }
        Self::check(entry, service, store).await?;
        *entry.grant.lock().await = Some(grant);
        Ok(())
    }
    #[cfg(test)]
    pub(crate) async fn unlock_fixture(
        &self,
        service: &LoginService,
        store: &settings::Store,
        owner: &str,
        handle: &str,
    ) -> Result<()> {
        let entry = self.entry(owner, handle).await?;
        Self::check(&entry, service, store).await?;
        self.commit_grant(
            &entry,
            service,
            store,
            owner,
            handle,
            entry.window.test_grant(),
        )
        .await
    }
    #[cfg(test)]
    pub(crate) async fn unlock_fixture_wait(
        &self,
        service: &LoginService,
        store: &settings::Store,
        owner: &str,
        handle: &str,
        entered: &tokio::sync::Notify,
        release: &tokio::sync::Notify,
    ) -> Result<()> {
        let entry = self.entry(owner, handle).await?;
        let _operation = entry
            .operation
            .try_lock()
            .map_err(|_| "星神穿戴正在处理，请稍后")?;
        Self::check(&entry, service, store).await?;
        *entry.grant.lock().await = None;
        entered.notify_one();
        release.notified().await;
        self.commit_grant(
            &entry,
            service,
            store,
            owner,
            handle,
            entry.window.test_grant(),
        )
        .await
    }
    async fn grant(entry: &Entry) -> Result<Grant> {
        entry
            .grant
            .lock()
            .await
            .clone()
            .ok_or("请先完成本次云端密码验证".into())
    }
    pub async fn query(
        &self,
        service: &LoginService,
        store: &settings::Store,
        owner: &str,
        handle: &str,
    ) -> Result<Catalog> {
        let entry = self.entry(owner, handle).await?;
        let _operation = entry
            .operation
            .try_lock()
            .map_err(|_| "星神穿戴正在处理，请稍后")?;
        Self::check(&entry, service, store).await?;
        let grant = Self::grant(&entry).await?;
        *entry.preview.lock().map_err(|_| "星神预览不可用")? = None;
        match service
            .run_stargod_equipment(
                grant,
                entry.paths.settings_source.clone(),
                &entry.paths.rule,
                &entry.paths.receipts,
                StargodAction::Catalog,
            )
            .await?
        {
            StargodOutput::Catalog(snapshot, receipts) => catalog(snapshot, receipts),
            _ => Err("星神穿戴查询结果无效".into()),
        }
    }
    pub async fn receipts(
        &self,
        service: &LoginService,
        store: &settings::Store,
        owner: &str,
        handle: &str,
    ) -> Result<Vec<SavedReceipt>> {
        let entry = self.entry(owner, handle).await?;
        let _operation = entry
            .operation
            .try_lock()
            .map_err(|_| "星神穿戴正在处理，请稍后")?;
        Self::check(&entry, service, store).await?;
        let grant = Self::grant(&entry).await?;
        match service
            .run_stargod_equipment(
                grant,
                entry.paths.settings_source.clone(),
                &entry.paths.rule,
                &entry.paths.receipts,
                StargodAction::Receipts,
            )
            .await?
        {
            StargodOutput::Receipts(rows) => Ok(receipt_rows(rows)),
            _ => Err("星神穿戴记录结果无效".into()),
        }
    }
    pub async fn preview(
        &self,
        service: &LoginService,
        store: &settings::Store,
        owner: &str,
        handle: &str,
        input: Input,
    ) -> Result<Preview> {
        let entry = self.entry(owner, handle).await?;
        let _operation = entry
            .operation
            .try_lock()
            .map_err(|_| "星神穿戴正在处理，请稍后")?;
        Self::check(&entry, service, store).await?;
        *entry.preview.lock().map_err(|_| "星神预览不可用")? = None;
        let selected = domain::Selection::rows(input.partner, input.rows, input.release)
            .map_err(|e| e.to_string())?;
        match service
            .run_stargod_equipment(
                Self::grant(&entry).await?,
                entry.paths.settings_source.clone(),
                &entry.paths.rule,
                &entry.paths.receipts,
                StargodAction::Preview(selected),
            )
            .await?
        {
            StargodOutput::Preview(plan) => {
                Self::check(&entry, service, store).await?;
                let id = uuid::Uuid::new_v4().to_string();
                let view = Preview {
                    preview_id: id.clone(),
                    partner: plan.selection.partner,
                    layout: plan.layout.clone(),
                    displaced: plan.displaced.clone(),
                    temporary: plan.temporary.clone(),
                };
                *entry.preview.lock().map_err(|_| "星神预览不可用")? = Some((id, plan));
                Ok(view)
            }
            _ => Err("星神穿戴预览结果无效".into()),
        }
    }
    pub async fn apply(
        &self,
        service: &LoginService,
        store: &settings::Store,
        owner: &str,
        handle: &str,
        preview_id: &str,
    ) -> Result<Applied> {
        let entry = self.entry(owner, handle).await?;
        let _operation = entry
            .operation
            .try_lock()
            .map_err(|_| "星神穿戴正在处理，请稍后")?;
        Self::check(&entry, service, store).await?;
        let (id, plan) = entry
            .preview
            .lock()
            .map_err(|_| "星神预览不可用")?
            .take()
            .ok_or("请先重新预览星神穿戴")?;
        if id != preview_id {
            return Err("星神穿戴预览已失效".into());
        }
        match service
            .run_stargod_equipment(
                Self::grant(&entry).await?,
                entry.paths.settings_source.clone(),
                &entry.paths.rule,
                &entry.paths.receipts,
                StargodAction::Apply(plan),
            )
            .await?
        {
            StargodOutput::Applied(receipt_id) => Ok(Applied { receipt_id }),
            _ => Err("星神穿戴执行结果无效".into()),
        }
    }
    pub async fn restore(
        &self,
        service: &LoginService,
        store: &settings::Store,
        owner: &str,
        handle: &str,
        receipt_id: &str,
    ) -> Result<()> {
        let entry = self.entry(owner, handle).await?;
        let _operation = entry
            .operation
            .try_lock()
            .map_err(|_| "星神穿戴正在处理，请稍后")?;
        Self::check(&entry, service, store).await?;
        *entry.preview.lock().map_err(|_| "星神预览不可用")? = None;
        match service
            .run_stargod_equipment(
                Self::grant(&entry).await?,
                entry.paths.settings_source.clone(),
                &entry.paths.rule,
                &entry.paths.receipts,
                StargodAction::Restore(receipt_id.into()),
            )
            .await?
        {
            StargodOutput::Restored => Ok(()),
            _ => Err("星神穿戴恢复结果无效".into()),
        }
    }
    pub async fn close(&self, owner: &str, handle: &str) -> Result<()> {
        let mut windows = self.windows.lock().await;
        let entry = windows
            .get(handle)
            .filter(|entry| entry.owner == owner)
            .ok_or("星神穿戴窗口已关闭")?;
        entry.window.cancel();
        windows.remove(handle);
        Ok(())
    }
    pub async fn close_owner(&self,owner:&str) {
        let mut windows=self.windows.lock().await;
        if let Ok(mut owners)=self.owners.lock() {owners.remove(owner);} else {
            self.closing.store(true,Ordering::SeqCst);
            for entry in windows.values() {entry.window.cancel();}windows.clear();return;
        }
        windows.retain(|_,entry|{if entry.owner==owner {entry.window.cancel();false}else{true}});
    }
    pub fn has_open_owner(&self,owner:&str)->bool{self.owners.lock().map(|owners|owners.contains_key(owner)).unwrap_or(true)}
    pub fn begin_power_pause(&self){self.power_paused.store(true,Ordering::SeqCst);if let Ok(mut owners)=self.owners.lock(){owners.clear();}if let Ok(mut windows)=self.windows.try_lock(){for entry in windows.values(){entry.window.cancel();}windows.clear();}}
    pub async fn drain_power_pause(&self){let mut windows=self.windows.lock().await;for entry in windows.values(){entry.window.cancel();}windows.clear();if let Ok(mut owners)=self.owners.lock(){owners.clear();}}
    pub fn resume_after_power(&self){if !self.closing.load(Ordering::SeqCst){self.power_paused.store(false,Ordering::SeqCst);}}
    pub fn begin_shutdown(&self) {
        self.closing.store(true,Ordering::SeqCst);
        if let Ok(mut windows)=self.windows.try_lock() {for entry in windows.values() {entry.window.cancel();}windows.clear();}
        if let Ok(mut owners)=self.owners.lock() {owners.clear();}
    }
    pub async fn shutdown(&self) {
        self.begin_shutdown();let mut windows=self.windows.lock().await;
        for entry in windows.values() {entry.window.cancel();}windows.clear();
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        self.closing.store(true,Ordering::SeqCst);
        if let Ok(owners)=self.owners.get_mut() {owners.clear();}
        for entry in self.windows.get_mut().values() {
            entry.window.cancel();
        }
    }
}
#[cfg(test)]
#[path = "controller_race_tests.rs"]
mod controller_race_tests;
fn receipt_rows(rows: Vec<(String, Receipt)>) -> Vec<SavedReceipt> {
    rows.into_iter()
        .map(|(id, row)| SavedReceipt {
            id,
            status: match row.status {
                Status::Pending => "pending",
                Status::Applied => "applied",
                Status::Restoring => "restoring",
                Status::Restored => "restored",
            }
            .into(),
            partner: row.partner,
            combination: row
                .combination
                .unwrap_or_else(|| vec![[row.target, row.copies]]),
        })
        .collect()
}
fn catalog(snapshot: domain::Snapshot, receipts: Vec<(String, Receipt)>) -> Result<Catalog> {
    let rules = domain::Rules::bundled().map_err(|e| e.to_string())?;
    let names: serde_json::Value =
        serde_json::from_str(include_str!("rules.json")).map_err(|_| "星神名称配置无效")?;
    let fish = snapshot
        .library
        .iter()
        .map(|row| {
            Ok(Fish {
                fish_id: row.fish_id,
                name: names["fish"][row.fish_id.to_string()]["name"]
                    .as_str()
                    .ok_or("星神名称缺失")?
                    .into(),
                career_type: rules.fish[&row.fish_id].career_type,
                star: row.star,
                capacity: rules
                    .capacity(row.fish_id, row.star)
                    .map_err(|e| e.to_string())?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let equipment = snapshot
        .equipment
        .layout()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|(partner_id, parts)| Equipment {
            partner_id,
            ordinary: parts
                .ordinary
                .into_iter()
                .map(|(slot, fish)| [u32::from(slot), fish])
                .collect(),
            extension: parts
                .extension
                .into_iter()
                .map(|(slot, fish)| [u32::from(slot), fish])
                .collect(),
        })
        .collect();
    Ok(Catalog {
        partners: snapshot
            .partners
            .into_iter()
            .map(|p| Partner {
                partner_id: p.partner_id,
                star: p.star,
                power: p.power,
            })
            .collect(),
        fish,
        equipment,
        receipts: receipt_rows(receipts),
    })
}
