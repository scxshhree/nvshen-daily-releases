use super::{envelope,files,generation,invalid,storage,Captured,DataScope,Entry,Kind,SecretVault};
use fs2::FileExt;
use serde::Serialize;
use std::{collections::BTreeSet,fs::{self,File,OpenOptions},path::{Path,PathBuf}};
use zeroize::Zeroizing;

pub(super) fn phase(stage: &str, error: String) -> String {
    format!("{stage}：{error}")
}

#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct TransferSummary {
    pub files:usize,pub accounts:usize,pub generation_changed:bool,pub original_device_must_remain_stopped:bool,
}
pub(crate) struct StoreLocks(Vec<File>);
impl StoreLocks {
    fn owned(data:&Path,leaves:&[&str])->Result<Self,String>{
        let mut held=Vec::new();
        for leaf in leaves{
            let path=data.join(leaf);crate::accounts::no_redirect(&path).map_err(|_|phase("核对本机存储锁路径",storage()))?;
            let lock=OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path).map_err(|_|phase("打开本机存储锁",storage()))?;
            lock.try_lock_exclusive().map_err(|error|phase(&format!("占用本机存储锁（{leaf}，{:?}）",error.kind()),storage()))?;held.push(lock);
        }
        Ok(Self(held))
    }
    #[cfg(windows)]
    pub(crate) fn workspace(data:&Path)->Result<Self,String>{
        Self::owned(data,&["accounts-v1.lock","settings-v1.lock",crate::care::runtime_store::OWNER_LOCK,"caretaker.lock"])
    }
    fn capture(data:&Path,legacy:Option<&Path>)->Result<Self,String>{
        let mut held=Self::owned(data,&["accounts-v1.lock","settings-v1.lock",crate::care::runtime_store::OWNER_LOCK,"caretaker.lock"])?;
        if let Some(legacy)=legacy {
            let path=legacy.join("unattended.lock");crate::accounts::no_redirect(&path).map_err(|_|storage())?;
            // A missing original lock is provenance, not permission to mint a substitute here.
            let lock=OpenOptions::new().read(true).write(true).open(path).map_err(|_|"原始来源尚无可接管的单拥有者锁，请先在原设备停止托管并完成原生来源初始化".to_owned())?;
            FileExt::try_lock_shared(&lock).map_err(|_|"原设备角色仍在使用原始来源，请停止后再迁移".to_owned())?;held.0.push(lock);
        }
        Ok(held)
    }
}
impl Drop for StoreLocks {fn drop(&mut self){for file in &self.0{let _=FileExt::unlock(file);}}}
fn stores(data:&Path)->(crate::accounts::Store,crate::settings::Store){
    (crate::accounts::Store::new(data.join("accounts-v1.json")),crate::settings::Store::new(data.join("settings-v1.protected")))
}
fn portable<'a>(entries:&'a[Entry],path:&str)->Result<&'a[u8],String>{
    entries.iter().find(|entry|entry.kind==Kind::Portable&&entry.path==path).map(|entry|entry.raw.as_slice()).ok_or_else(invalid)
}
fn portable_entry(path:&str,raw:Zeroizing<Vec<u8>>)->Entry{Entry{path:path.into(),kind:Kind::Portable,raw}}
fn legacy_source(data:&Path)->Result<Option<PathBuf>,String>{
    crate::settings::Store::new(data.join("settings-v1.protected")).legacy_source()
}
fn only_local_preferences(data: &Path, source: Option<&Path>, captured: &Captured) -> Result<bool, String> {
    use crate::settings::migration_transfer as settings;
    for leaf in ["accounts_saved.json", "legacy/accounts_saved.json"] {
        let path = data.join(leaf);
        crate::accounts::no_redirect(&path).map_err(|_| storage())?;
        if path.try_exists().map_err(|_| storage())? {
            return Ok(false);
        }
    }
    let path = data.join("settings-v1.protected");
    let default_workspace = match source {
        None => false,
        Some(source) if data.canonicalize().map_err(|_| storage())?.join("legacy") == source => {
            let store = crate::settings::Store::new(path.clone());
            if store.snapshot()?.task_source != Some(crate::settings::TaskSource::Local) {
                return Ok(false);
            }
            let mut files = fs::read_dir(source).map_err(|_| storage())?;
            if !files.next().transpose().map_err(|_| storage())?
                .is_some_and(|entry| entry.file_name() == "unattended.lock") || files.next().is_some() {
                return Ok(false);
            }
            true
        }
        Some(_) => return Ok(false),
    };
    let mut found_settings = false;
    for entry in &captured.entries {
        match entry.kind {
            Kind::Settings if !found_settings => found_settings = true,
            Kind::Raw if default_workspace && entry.path == "legacy/unattended.lock" && entry.raw.is_empty() => continue,
            Kind::Raw if settings::is_local_preference_backup(&entry.path, &entry.raw) => {}
            _ => return Ok(false),
        }
        if !settings::only_local_preferences(&path, &entry.raw, default_workspace)? {
            return Ok(false);
        }
    }
    Ok(found_settings)
}
/// Native host must pause/drain its existing login, batch and StarGod owners before entry.
/// Sink sees only the authenticated sealed package, while original leases remain held.
pub fn export(root:&Path,password:&str,sink:impl FnOnce(&[u8])->Result<(),String>)->Result<TransferSummary,String>{
    export_with_publication_guard(root,password,sink,||Ok(()))
}

/// The host guard is acquired after sealing and held until the selected sink returns.
pub fn export_with_publication_guard<G>(
    root:&Path,password:&str,sink:impl FnOnce(&[u8])->Result<(),String>,
    guard:impl FnOnce()->Result<G,String>,
)->Result<TransferSummary,String>{
    export_scoped(root,DataScope::DedicatedDirectory,password,sink,guard)
}
pub fn export_scoped<G>(
    root:&Path,scope:DataScope,password:&str,sink:impl FnOnce(&[u8])->Result<(),String>,
    guard:impl FnOnce()->Result<G,String>,
)->Result<TransferSummary,String>{
    if !envelope::valid_password(password){return Err("迁移密码需为 12 至 1024 字节".into());}
    let exclusive=generation::Exclusive::acquire(root).map_err(|error|phase("锁定迁移目录",error))?;
    #[cfg(windows)]
    crate::legacy_attach::require_ready(root)?;
    let data=generation::folder(root).map_err(|error|phase("查找原工作区",error))?;
    let legacy=legacy_source(&data).map_err(|error|phase("读取原设置来源",error))?;
    let _stores=StoreLocks::capture(&data,legacy.as_deref()).map_err(|error|phase("锁定原工作区",error))?;
    let (accounts,settings)=stores(&data);
    let account_snapshot=accounts.snapshot().map_err(|_|phase("读取原账号",invalid()))?;
    let settings_revision=settings.snapshot().map_err(|error|phase("读取原设置",error))?.revision;
    let mut captured=Captured::load_scoped(&data,legacy.as_deref(),true,
        scope==DataScope::LegacyAndroidPackage&&data==root)
        .map_err(|error|phase("读取原工作区快照",error))?;
    let fingerprint=captured.fingerprint();
    let mut vault=SecretVault::default();
    for entry in &captured.entries{
        if entry.path == format!("data/{}", crate::login::xigu::PROFILE_FILE) {
            crate::login::xigu::capture(&entry.raw, &mut vault)?;
        }
        if entry.kind==Kind::Accounts{
            crate::accounts::migration::capture(&entry.raw,&mut vault)
                .map_err(|error|phase("验证导出账号凭据",error))?;
        }
    }
    crate::history::migration::capture(&data.join(crate::history::migration::LEAF),&mut vault)
        .map_err(|error|phase("验证导出任务历史",error))?;
    let mut lineage=crate::migration_lineage::Capture::new();
    crate::migration_lineage::capture_database_snapshot(&captured,&data,legacy.as_deref(),&mut lineage)?;
    let settings_plain=crate::settings::migration_transfer::capture(&settings,settings_revision.as_deref())
        .map_err(|error|phase("验证导出设置",error))?;
    let runtime=crate::care::runtime_store::Store::new(data.join("caretaker.protected"))
        .map_err(|error|phase("打开原托管记录",error))?;
    let runtime_plain=crate::care::runtime_store::migration_transfer::capture(&runtime,&mut lineage)
        .map_err(|error| format!("托管历史：{error}"))?;
    let lineage_plain=lineage.finish().map_err(|error| format!("历史来源清单：{error}"))?;
    captured.recheck().map_err(|error|phase("复查导出工作区",error))?;
    let latest_settings=settings.snapshot().map_err(|error|phase("复查导出设置",error))?;
    let latest_accounts=accounts.snapshot().map_err(|_|phase("复查导出账号",invalid()))?;
    if latest_settings.revision!=settings_revision||latest_accounts.revision!=account_snapshot.revision{
        return Err(phase("导出期间的账号或设置已变化",storage()));
    }
    let mut ancestors=generation::ancestors(root).map_err(|error|phase("读取迁移来源索引",error))?;
    if !ancestors.contains(&fingerprint){ancestors.push(fingerprint.clone());}
    if ancestors.len()>32{return Err("迁移链已超过 32 次，原数据保留".into());}
    let count=captured.entries.len();
    // The physical handles/SQLite snapshots remain in Captured through the sink.
    let mut packed=std::mem::take(&mut captured.entries);
    packed.extend(vault.into_entries());packed.push(portable_entry("portable/settings",settings_plain));packed.push(portable_entry("portable/runtime",runtime_plain));packed.push(portable_entry("portable/lineage",lineage_plain));
    let plain=files::encode(&packed,ancestors).map_err(|error|phase("封装导出文件",error))?;
    drop(packed);
    let sealed=envelope::seal(password,&plain).map_err(|error|phase("加密导出文件",error))?;
    drop(plain);
    captured.recheck().map_err(|error|phase("复查加密后的原工作区",error))?;
    let publication = {
        let _foreground=guard()?;
        // A provider can publish the file and lose its completion receipt.
        // Both the pause and the snapshot checkpoint must precede publication.
        generation::set_source_hold(&exclusive).map_err(|error|phase("保存迁移暂停标记",error))?;
        generation::save_checkpoint(&exclusive.root,fingerprint).map_err(|error|phase("保存迁移来源校验点",error))?;
        sink(&sealed)
    };
    captured.recheck().map_err(|error|phase("复查文件选窗返回后的原工作区",error))?;
    publication?;
    Ok(TransferSummary{files:count,accounts:account_snapshot.accounts.len(),generation_changed:false,original_device_must_remain_stopped:true})
}
/// Verifies the entire package before touching destination storage, then publishes one pointer.
pub fn import(root:&Path,sealed:&[u8],password:&str)->Result<TransferSummary,String>{
    import_with_publication_guard(root,sealed,password,false,||Ok(()))
}

/// A paused source may receive only a descendant of its own nonempty export.
/// Do not clear its durable pause when the returning generation is published.
pub fn import_return(root:&Path,sealed:&[u8],password:&str)->Result<TransferSummary,String>{
    import_with_publication_guard(root,sealed,password,true,||Ok(()))
}

/// Applies the same destination and lineage checks, with a host guard at pointer publication.
pub fn import_with_publication_guard<G>(
    root:&Path,sealed:&[u8],password:&str,returning:bool,guard:impl FnOnce()->Result<G,String>,
)->Result<TransferSummary,String>{
    import_scoped(root,DataScope::DedicatedDirectory,sealed,password,returning,guard)
}
pub fn import_scoped<G>(
    root:&Path,scope:DataScope,sealed:&[u8],password:&str,returning:bool,guard:impl FnOnce()->Result<G,String>,
)->Result<TransferSummary,String>{
    import_prepared_scoped(root,scope,prepare_import(sealed,password)?,returning,guard)
}

/// Authenticated package material with no serialization or file side effects.
pub struct PreparedImport {
    manifest: files::Manifest,
    entries: Vec<Entry>,
    vault: SecretVault,
}

/// Reject a bad password or package before pausing the destination host.
pub fn prepare_import(sealed:&[u8],password:&str)->Result<PreparedImport,String>{
    let plain=envelope::open(password,sealed)?;let(manifest,mut entries)=files::decode(&plain)?;drop(plain);
    if !manifest.ancestors.contains(&manifest.fingerprint){return Err(invalid());}
    let vault=SecretVault::take_entries(&mut entries)?;
    for entry in &entries {
        if entry.path == format!("data/{}", crate::login::xigu::PROFILE_FILE) {
            crate::login::xigu::restore(&entry.raw, &vault)?;
        }
    }
    for path in ["portable/settings","portable/runtime","portable/lineage"] {
        portable(&entries,path)?;
    }
    Ok(PreparedImport{manifest,entries,vault})
}

/// Destination barriers, source lineage, and publication are still checked at install time.
pub fn import_prepared_scoped<G>(
    root:&Path,scope:DataScope,package:PreparedImport,returning:bool,guard:impl FnOnce()->Result<G,String>,
)->Result<TransferSummary,String>{
    let PreparedImport{manifest,entries,vault}=package;
    // Demand all source-owned portable verifier products before creating a staging directory.
    let settings_plain=portable(&entries,"portable/settings")?;
    let runtime_plain=portable(&entries,"portable/runtime")?;
    let lineage_plain=portable(&entries,"portable/lineage")?;
    let exclusive=generation::Exclusive::acquire(root).map_err(|error|phase("锁定迁移目录",error))?;
    #[cfg(windows)]
    crate::legacy_attach::require_ready(root)?;
    if returning&&!generation::source_hold(&exclusive.root).map_err(|error|phase("读取迁移暂停标记",error))?{
        return Err("原设备没有有效的迁移暂停标记，未导入回迁包".into());
    }
    let old_pointer=generation::pointer_revision(root).map_err(|error|phase("读取原工作区索引",error))?;
    let current=generation::folder(root).map_err(|error|phase("查找原工作区",error))?;
    let current_legacy=legacy_source(&current).map_err(|error|phase("读取原设置来源",error))?;
    let _stores=StoreLocks::capture(&current,current_legacy.as_deref()).map_err(|error|phase("锁定原工作区",error))?;
    let package_root = scope == DataScope::LegacyAndroidPackage && current == root;
    let captured=Captured::load_scoped(&current,current_legacy.as_deref(),returning,package_root)
        .map_err(|error|phase("读取原工作区快照",error))?;
    let before=captured.fingerprint();
    // Empty sources share the same fingerprint, so none can prove a return.
    if returning&&(captured.entries.is_empty()||manifest.fingerprint==before){
        return Err("请选择接收设备重新导出的回迁包，不能使用本机原先导出的包".into());
    }
    // Only a dedicated root captures every settings backup used to prove this.
    let preference_only = !returning && !package_root && old_pointer.is_none()
        && !captured.entries.is_empty()
        && !generation::has_transfer_state(root)? && !generation::has_retained_generation(root)?
        && only_local_preferences(&current, current_legacy.as_deref(), &captured)?;
    // A return transfer may replace only the exact unchanged export generation.
    let incoming_legacy_files = entries.iter().filter_map(Entry::legacy_transfer_file).collect::<BTreeSet<_>>();
    let incoming_discovery = entries.iter().filter_map(Entry::discovery_key).collect::<BTreeSet<_>>();
    let mut older_export = None;
    if (returning||!captured.entries.is_empty()&&!preference_only)&&(!manifest.ancestors.contains(&before)||!generation::checkpoint_matches(root,&before)?){
        // Older checkpoints omitted these files. Keep the local originals when
        // their prior export is proven and the other device brings no competing copy.
        if returning && !entries.iter().any(|entry| entry.omitted_by_pre_discovery_export(package_root)) {
            for included_lists in [None, Some(true), Some(false)] {
                if included_lists.is_some_and(|lists|
                    incoming_legacy_files.iter().any(|file| !lists || !file.is_list())
                ) {
                    continue;
                }
                let older = captured.older_fingerprint(included_lists);
                if older != before && manifest.fingerprint != older
                    && manifest.ancestors.contains(&older) && generation::checkpoint_matches(root,&older)?
                {
                    older_export = Some(included_lists);
                    break;
                }
            }
        }
        if older_export.is_none() {
            return Err("目标设备已有独立数据或导出后产生了新记录，未覆盖；请先保存该设备的迁移包".into());
        }
    }
    let staged=generation::Staged::new(&exclusive).map_err(|error|phase("创建迁入工作区",error))?;
    let generation=staged.path();
    for entry in &entries {
        if entry.path == format!("data/{}", crate::login::xigu::PROFILE_FILE) {
            let output = crate::login::xigu::restore(&entry.raw, &vault)?;
            staged.write(&entry.path, &output).map_err(|error| phase("恢复渠道配置", error))?;
        } else if entry.kind==Kind::Raw||entry.kind==Kind::CareAnchor{staged.write(&entry.path,&entry.raw).map_err(|error|phase("写入迁入文件",error))?;}
        if entry.kind==Kind::Accounts{
            let output=crate::accounts::migration::restore(&entry.raw,&vault).map_err(|error|phase("恢复迁入账号",error))?;
            staged.write(&entry.path,&output).map_err(|error|phase("写入迁入账号",error))?;
        }
    }
    if returning {
        for entry in &captured.entries {
            if entry.path == format!("data/{}", crate::login::xigu::PROFILE_FILE)
                && !entries.iter().any(|incoming| incoming.path == entry.path)
            {
                staged.write(&entry.path, &entry.raw).map_err(|error| phase("保留本机渠道配置", error))?;
            }
            if entry.discovery_key().is_some_and(|key| !incoming_discovery.contains(&key)) {
                staged.write(&entry.path, &entry.raw).map_err(|error|phase("保留本机活动记录",error))?;
            }
            let Some(file) = entry.legacy_transfer_file() else { continue };
            // A prior client can install those raw files but leave them out of
            // a descendant export. Missing rows must not erase local originals.
            if !incoming_legacy_files.contains(&file)
                && (file.is_cycle_or_claims()
                    || older_export.flatten().is_some_and(|included_lists| entry.omitted_by_older_export(included_lists)))
            {
                staged.write(&entry.path, &entry.raw).map_err(|error|phase("保留本机旧版记录",error))?;
            }
        }
    }
    crate::history::migration::restore(&generation.join(crate::history::migration::LEAF),&vault)
        .map_err(|error|phase("恢复迁入的执行历史",error))?;
    crate::settings::migration_transfer::install(&generation.join("settings-v1.protected"),&generation.join("legacy"),settings_plain)
        .map_err(|error|phase("恢复迁入的设置",error))?;
    // Login and task sends share the new generation's Store locks immediately.
    staged.write("data/accounts-v1.lock",b"").map_err(|error|phase("初始化迁入的账号锁",error))?;
    staged.write("data/settings-v1.lock",b"").map_err(|error|phase("初始化迁入的设置锁",error))?;
    let runtime_cipher=crate::care::runtime_store::migration_transfer::install_base(&generation.join("caretaker.protected"),runtime_plain)
        .map_err(|error|phase("恢复迁入的托管基底",error))?;
    crate::migration_lineage::install(generation,&generation.join("legacy"),lineage_plain,runtime_cipher.as_deref().map(Vec::as_slice))
        .map_err(|error| format!("写入历史来源清单：{error}"))?;
    let runtime=crate::care::runtime_store::Store::new(generation.join("caretaker.protected"))?;
    crate::care::runtime_store::migration_transfer::verify_installed(&runtime,runtime_plain)
        .map_err(|error| format!("核对迁入的托管历史：{error}"))?;
    let(accounts,settings)=stores(generation);
    let restored=accounts.snapshot().map_err(|_|invalid())?;settings.snapshot()?;
    crate::migration_lineage::verify_databases(generation,Some(&generation.join("legacy")))
        .map_err(|error| format!("核对迁入的账本：{error}"))?;
    captured.recheck().map_err(|error|phase("复查原工作区快照",error))?;
    if generation::pointer_revision(root).map_err(|error|phase("复查原工作区索引",error))?!=old_pointer
        || (preference_only && (generation::has_transfer_state(root)?
            || !only_local_preferences(&current, current_legacy.as_deref(), &captured)?)){return Err(phase("原工作区快照已变更",storage()));}
    let files=entries.iter().filter(|entry|entry.kind!=Kind::Portable).count();
    // Staged::commit has no fallible work after the atomic pointer replacement.
    staged.commit(manifest.ancestors,guard)?;
    Ok(TransferSummary{files,accounts:restored.accounts.len(),generation_changed:true,original_device_must_remain_stopped:true})
}
