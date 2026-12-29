use super::*;
use source_files::{Directory, SourceFile};
use std::borrow::Cow;

const TASKS:&str="task_params.json";
const CARE:&str="unattended_settings.json";
const DESKTOP:&str="desktop_settings.json";
const WHITELIST:&str="whitelist.json";
// The extensible private desktop object remains readable by older executables.
pub(super) const RESTORED_WHITELIST:&str="nvshen_restored_whitelist";
pub(super) const RETAINED_DESKTOP_SOURCE:&str="nvshen_retained_desktop_source";
const ALLOWED:[&str;4]=[TASKS,CARE,DESKTOP,WHITELIST];
type Files=BTreeMap<String,Vec<u8>>;

pub(super) fn restored_whitelist(doc:&Document)->Option<&Value>{
    doc.desktop.get(RESTORED_WHITELIST)
}
pub(super) fn effective_whitelist<'a>(restored:Option<&'a Value>,original:Option<&SourceFile>)->Result<Option<Cow<'a,Value>>>{
    match restored{
        Some(value)=>Ok(Some(Cow::Borrowed(value))),
        None=>original.map(|file|source_files::object(file.raw()).map(Cow::Owned)).transpose(),
    }
}
pub(super) fn whitelist_hash(restored:Option<&Value>,original:Option<&SourceFile>)->Option<String>{
    restored.map(|value|digest(value.to_string().as_bytes()))
        .or_else(||original.map(|file|file.mark().hash().to_owned()))
}

struct Source {
    directory:Directory,
    files:BTreeMap<String,Option<SourceFile>>,
}
impl Source {
    fn capture(doc:&Document)->Result<Option<Self>> {
        let Some(path)=&doc.legacy_source else {
            if doc.stonedun_import.is_some() || !doc.archive.is_empty(){return Err(storage_error());}
            return Ok(None);
        };
        TowerPaidOrigin::check_source(path)?;
        let directory=Directory::capture(path)?;
        let mut files=BTreeMap::new();
        for name in source_files::CONFIGS.into_iter().chain([DESKTOP,WHITELIST]) {
            if name==WHITELIST && restored_whitelist(doc).is_some(){continue;}
            let file=SourceFile::capture(&path.join(name),MAX_BYTES as u64)?;
            if name==DESKTOP {
                let original=file.as_ref().map(|v|source_files::object(v.raw())).transpose()?;
                // A partial import can retain past preferences without taking a new source file.
                let expected = if doc.stonedun_import.is_some()
                    && doc.desktop.get(RETAINED_DESKTOP_SOURCE) == Some(&Value::Bool(true))
                { None } else { doc.archive.get(name) };
                if original.as_ref()!=expected {return Err(format!("{name} 与当前设置的原来源不一致"));}
            }
            files.insert(name.to_owned(),file);
        }
        source_files::verify_source_configs(doc, &directory, &files)?;
        let source=Self{directory,files};
        source.current()?;
        Ok(Some(source))
    }
    fn current(&self)->Result<()> {
        self.directory.recheck()?;
        source_files::absent(&self.directory.path().join("settings_restore.pending.json"))?;
        for (name,file) in &self.files {
            source_files::recheck_file(&self.directory.path().join(name),file.as_ref())?;
        }
        self.directory.recheck()
    }
    fn bytes(&self,name:&str)->Option<&[u8]>{self.files.get(name)?.as_ref().map(SourceFile::raw)}
}

fn task_values(doc:&Document)->Result<Value> {
    let mut rows=doc.archive.get(TASKS).and_then(Value::as_object).cloned().unwrap_or_default();
    let defaults=default_document().params;
    for (key,value) in &doc.params {
        if rows.contains_key(key) || defaults.get(key)!=Some(value){rows.insert(key.clone(),value.clone());}
    }
    Ok(Value::Object(rows))
}
fn bytes_for(name:&str,value:&Value,source:Option<&Source>)->Result<Vec<u8>> {
    if let Some(raw)=source.and_then(|s|s.bytes(name)) {
        let original=source_files::object(raw)?;
        if &original==value || name==CARE && care::validate(&original)?==*value {return Ok(raw.to_vec());}
    }
    serde_json::to_vec(value).map_err(|_|storage_error())
}

// These tasks can change spending, combat authorization or source ownership.
// A legacy settings ZIP contains neither the original grant nor its identity.
fn controlled_task(key:&str)->bool {
    matches!(key,"dispatch"|"recruit"|"fastcombat"|"tower"|"arena"|"guildboss"|"guildrace"|
        "totem"|"wish"|"stargod"|"stargodup"|"gemrealm"|"arenateam"|"arenamany"|"elitematch"|
        "heaven"|"element"|"mallbuy"|"mallbuy_daily"|"valentine"|"guildsecret"|"guildbox"|
        "battlepass"|"practise"|"labyrinth"|"interstellar"|"crossarena"|"crossladder"|"exchange"|"blackshop"|"date"|"helper"|"actchain"|
        "guildwar"|"pvp"|"halidom"|
        "chains"|"giftcode"|"donate"|"equipmake"|"usegift"|"sweep"|"actclaim"|"festivalclaim"|
        "daily_complete") || crate::cycle_groups::KEYS.contains(&key)
}

fn restore_preference(task: &str, field: &str, previous: Option<&Value>, next: &Value) -> bool {
    match (task, field) {
        (_, "dry_run") => next == &Value::Bool(true),
        ("arena", "pick" | "is_auto") | ("guildboss", "formation_type")
        | ("fastcombat", "stop_on_empty") | ("element", "skip_animation")
        | ("interstellar", "skip_fight") | ("gemrealm", "list_players" | "show_detail")
        | ("crossarena" | "crossladder", "times") => true,
        ("arenateam" | "arenamany" | "elitematch", "times") => {
            // These modes never buy attempts. Zero is still an effective off switch.
            let before = previous.map_or(Some(1), Value::as_u64);
            before.zip(next.as_u64()).is_some_and(|(old, new)| (old == 0) == (new == 0))
        }
        _ => false,
    }
}

fn restore_task_row(task: &str, prior: Option<&Value>, patch: &Value, controlled: bool) -> Result<Value> {
    let invalid = || format!("{task} 参数没有对应的原任务格式");
    let mut row = match prior {
        Some(prior) => prior.as_object().ok_or_else(invalid)?.clone(),
        None if !controlled => Map::new(),
        None => return Err(invalid()),
    };
    let patch = patch.as_object().ok_or_else(invalid)?;
    let fields = contract()["params"][task]["fields"].as_array()
        .ok_or_else(|| format!("不能改变无法核实的原任务：{task}"))?;
    for (field, value) in patch {
        let previous = row.get(field);
        if previous == Some(value) { continue; }
        if field == "dry_run" && previous == Some(&Value::Bool(true)) && value == &Value::Bool(false) {
            return Err(format!("{task} 已设为只查看，请在原任务设置中修改，本次未恢复"));
        }
        if controlled && !restore_preference(task, field, previous, value) {
            return Err(format!("{task} 涉及来源、执行或消费授权，请在原任务设置中修改，本次未恢复"));
        }
        let spec = fields.iter().find(|spec| spec["name"].as_str() == Some(field));
        if !spec.is_some_and(|spec| validate_field(spec, value)) {
            return Err(format!("{task} 的 {field} 参数无效，未恢复"));
        }
        row.insert(field.clone(), value.clone());
    }
    Ok(Value::Object(row))
}

fn restore_tasks(doc:&mut Document,value:&Value)->Result<()> {
    let incoming=value.as_object().ok_or_else(storage_error)?;
    let mut changed=Vec::new();
    for (key, patch) in incoming {
        let old=doc.params.get(key);
        if old == Some(patch) { continue; }
        let local_star_paid = key == "stonedun"
            && [old, Some(patch)].into_iter().flatten().any(|row| row.get(stonedun::LOCAL_PAID) == Some(&Value::Bool(true)));
        // Missing rows or fields cannot reset current settings or revoke native grants.
        let restored = restore_task_row(key, old, patch, controlled_task(key) || local_star_paid)?;
        if Some(&restored) != old {
            doc.params.insert(key.clone(), restored);
            changed.push(key);
        }
    }
    for key in changed {Store::validate_edited_task(doc,key)?;}
    Ok(())
}
fn restore_care(doc:&mut Document,raw:&Value)->Result<()> {
    let next=care::validate(raw)?;
    if next==doc.care{return Ok(());}
    let current=&doc.care;
    let allowed = |a: &Value, b: &Value| {
        // Validation fixes each profile's shape before comparing the non-schedule fields.
        let same_except = |section: &str, fields: &[&str]| {
            a[section].as_object().is_some_and(|row| {
                row.iter().all(|(key, value)| {
                    fields.contains(&key.as_str()) || b[section].get(key) == Some(value)
                })
            })
        };
        a["spending"] == b["spending"] && same_except("dispatch", &["interval_min"])
            && same_except("daily", &["time", "catch_up", "retry_min", "max_retries"])
            && same_except("gem", &["interval_min"])
            && same_except("exploration", &["time", "interval_min"])
            && same_except("goldtouch", &["interval_min"])
    };
    let a=current["roles"].as_object().ok_or_else(storage_error)?;
    let b=next["roles"].as_object().ok_or_else(storage_error)?;
    if !allowed(current, &next) || a.len() != b.len()
        || a.iter().any(|(key, profile)| b.get(key).is_none_or(|next| !allowed(profile, next))) {
        return Err("备份会改变任务启用、目标、消费、派遣或单号归属；请在对应设置中明确修改".into());
    }
    let recruit = recruit_policy::prepare(doc)?;
    doc.care=next;
    // Only the care snapshot changes; the original policy intent and task row stay intact.
    recruit.retain_intents(doc)?;
    dispatch_saved_edits::record(doc)?;
    Ok(())
}
fn apply(doc:&mut Document,source:Option<&Source>,files:&Files)->Result<()> {
    dispatch_saved_edits::verify(doc)?;
    recruit_policy::verify(doc)?;
    for (name,raw) in files {
        let mut value=source_files::object(raw).map_err(|_|format!("{name} 格式无效"))?;
        match name.as_str() {
            TASKS=>restore_tasks(doc,&value)?,
            CARE=>restore_care(doc,&value)?,
            DESKTOP=>{
                let next=desktop::parse(&value)?;
                let row=doc.desktop.as_object_mut().ok_or_else(storage_error)?;
                row.insert("close_to_tray".into(),next.close_to_tray.into());
                row.insert("prevent_sleep".into(),next.prevent_sleep.into());
            }
            WHITELIST=>{
                crate::settings_backup::normalize_restored_whitelist(&mut value)?;
                if restored_whitelist(doc).is_none()
                    && source.and_then(|s|s.bytes(WHITELIST)).and_then(|raw|source_files::object(raw).ok()).as_ref()==Some(&value){
                    continue;
                }
                doc.desktop.as_object_mut().ok_or_else(storage_error)?
                    .insert(RESTORED_WHITELIST.into(),value);
            }
            _=>return Err("备份含不支持的文件".into()),
        }
    }
    dispatch_saved_edits::verify(doc)?;
    recruit_policy::verify(doc)
}
impl Store {
    fn backup_input(&self,revision:Option<&str>)->Result<(Document,Option<Source>)>{
        let raw=read(&self.path)?;
        if raw.as_ref().map(|r|digest(r)).as_deref()!=revision{return Err("设置版本已变，请重新选择备份".into());}
        let doc=decode(raw.as_deref().map(Vec::as_slice))?;
        let _=view(doc.clone(),revision.map(str::to_owned))?;
        let source=Source::capture(&doc)?;
        Ok((doc,source))
    }
    pub fn backup_files(&self,revision:Option<&str>)->Result<Files>{
        if revision.is_none(){return Err("还没有已保存的设置，未创建默认值备份".into());}
        let (doc,source)=self.backup_input(revision)?;
        let mut desktop = doc.desktop.clone();
        let fields = desktop.as_object_mut().ok_or_else(storage_error)?;
        // The legacy ZIP accepts exactly its three original desktop keys.
        fields.remove(ACTIVITY_DISCOVERY_ENABLED);
        fields.remove(RESTORED_WHITELIST);
        fields.remove(RETAINED_DESKTOP_SOURCE);
        fields.remove(LAST_LOGIN_NAME);
        fields.remove(LEGACY_LOGIN_CHANNEL);
        if fields.len()!=3 {
            return Err("桌面设置含旧版备份格式不支持的字段，原设置保留".into());
        }
        let mut files=Files::new();
        let whitelist=restored_whitelist(&doc).map(serde_json::to_vec).transpose().map_err(|_|storage_error())?;
        for (name,value) in [(TASKS,task_values(&doc)?),(CARE,doc.care),(DESKTOP,desktop)] {
            files.insert(name.into(),bytes_for(name,&value,source.as_ref())?);
        }
        if let Some(raw)=whitelist.or_else(||source.as_ref().and_then(|s|s.bytes(WHITELIST)).map(<[u8]>::to_vec)){
            files.insert(WHITELIST.into(),raw);
        }
        crate::settings_backup::validate_files(&files)?;
        if let Some(source)=&source{source.current()?;}
        if read(&self.path)?.as_ref().map(|r|digest(r)).as_deref()!=revision{return Err("导出期间设置已变化".into());}
        Ok(files)
    }
    fn prepare_backup_restore(&self,revision:Option<&str>,files:&Files)->Result<(Document,Option<Source>,bool)>{
        if files.is_empty() || files.keys().any(|s|!ALLOWED.contains(&s.as_str())) {return Err("设置备份范围无效".into());}
        crate::settings_backup::validate_files(files)?;
        let (mut proposed,source)=self.backup_input(revision)?;
        let before=serde_json::to_vec(&proposed).map_err(|_|storage_error())?;
        apply(&mut proposed,source.as_ref(),files)?;
        let after=serde_json::to_vec(&proposed).map_err(|_|storage_error())?;
        Ok((proposed,source,before!=after))
    }
    pub fn preview_backup_restore(&self,revision:Option<&str>,files:&Files)->Result<()>{
        let (proposed,source,_)=self.prepare_backup_restore(revision,files)?;
        view(proposed,revision.map(str::to_owned))?;
        if let Some(source)=&source{source.current()?;}
        if read(&self.path)?.as_ref().map(|r|digest(r)).as_deref()!=revision{return Err("检查期间设置已变化".into());}
        Ok(())
    }
    pub fn restore_backup_files(&self,revision:Option<&str>,files:&Files)->Result<Snapshot>{
        let (proposed,source,changed)=self.prepare_backup_restore(revision,files)?;
        let recheck=||if let Some(s)=&source{s.current()}else{Ok(())};
        if revision.is_some() && !changed {
            recheck()?;
            if read(&self.path)?.as_ref().map(|r|digest(r)).as_deref()!=revision{return Err("确认期间设置已变化".into());}
            return view(proposed,revision.map(str::to_owned));
        }
        self.update_checked(revision,|doc|{*doc=proposed;Ok(())},recheck)
    }
}

#[cfg(all(test,windows))]
mod tests {
    use super::*;
    fn map(rows:&[(&str,Value)])->Files {
        rows.iter().map(|(k,v)|((*k).into(),serde_json::to_vec(v).unwrap())).collect()
    }
    fn document(store:&Store)->Value{
        serde_json::to_value(decode(read(&store.path).unwrap().as_deref().map(Vec::as_slice)).unwrap()).unwrap()
    }
    #[test]
    fn legacy_zip_partial_source_retains_desktop_preferences_without_adopting_late_file() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first");
        let partial = root.path().join("partial");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&partial).unwrap();
        let desktop = br#"{"schema":1,"close_to_tray":false,"prevent_sleep":true}"#;
        fs::write(first.join(DESKTOP), desktop).unwrap();
        fs::write(first.join(TASKS), br#"{"bag":{"pages":2}}"#).unwrap();
        fs::write(partial.join("gui_state.json"), br#"{"checked":["sign"]}"#).unwrap();
        let path = root.path().join("settings.protected");
        let store = Store::new(path.clone());
        let first_settings = store.import_folder(None, &first).unwrap();
        let partial_settings = store.import_folder(first_settings.revision.as_deref(), &partial).unwrap();
        let reopened = Store::new(path.clone());
        let revision = partial_settings.revision.as_deref();

        let zip = crate::settings_backup::encode(&reopened.backup_files(revision).unwrap()).unwrap();
        let backup = crate::settings_backup::decode(&zip).unwrap();
        assert_eq!(source_files::object(&backup[DESKTOP]).unwrap(), source_files::object(desktop).unwrap());
        assert_eq!(source_files::object(&backup[TASKS]).unwrap()["bag"]["pages"], 2);
        assert_eq!(document(&reopened)["archive"][DESKTOP], source_files::object(desktop).unwrap());
        let patch = map(&[(DESKTOP, json!({"schema":1,"close_to_tray":true,"prevent_sleep":true}))]);
        reopened.preview_backup_restore(revision, &patch).unwrap();
        let updated = reopened.restore_backup_files(revision, &patch).unwrap();
        assert_eq!(updated.selected, partial_settings.selected);
        assert!(reopened.desktop_preferences().unwrap().options.close_to_tray);
        assert_eq!(fs::read(first.join(DESKTOP)).unwrap(), desktop);
        assert!(!partial.join(DESKTOP).exists());

        fs::write(partial.join(DESKTOP), desktop).unwrap();
        let revision = updated.revision.as_deref();
        let before = fs::read(&path).unwrap();
        assert!(reopened.backup_files(revision).is_err());
        assert!(reopened.restore_backup_files(revision, &patch).is_err());
        assert_eq!(fs::read(path).unwrap(), before);
    }
    #[test]
    fn legacy_zip_crossladder_keeps_omitted_fields_and_never_reenables_play() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.protected");
        let store = Store::new(path.clone());
        let initial = store.create_local_workspace(None).unwrap();
        let saved = store.save_task(initial.revision.as_deref(), "crossladder",
            json!({"times": 9, "dry_run": true})).unwrap();
        let patch = map(&[(TASKS, json!({"crossladder":{"times":5}}))]);
        let before = fs::read(&path).unwrap();
        store.preview_backup_restore(saved.revision.as_deref(), &patch).unwrap();
        assert_eq!(fs::read(&path).unwrap(), before);
        let restored = store.restore_backup_files(saved.revision.as_deref(), &patch).unwrap();
        let on_disk = Store::new(path.clone()).snapshot().unwrap();
        assert_eq!(on_disk.revision, restored.revision);
        assert_eq!(on_disk.params["crossladder"]["times"], 5);
        assert_eq!(on_disk.params["crossladder"]["dry_run"], true);
        let unchanged = fs::read(&path).unwrap();
        for row in [json!({"times":0}), json!({"times":5,"dry_run":false})] {
            let invalid = map(&[(TASKS, json!({"crossladder":row}))]);
            assert!(store.preview_backup_restore(restored.revision.as_deref(), &invalid).is_err());
            assert!(store.restore_backup_files(restored.revision.as_deref(), &invalid).is_err());
            assert_eq!(fs::read(&path).unwrap(), unchanged);
        }
    }
    #[test]
    fn legacy_zip_crossarena_restores_count_but_cannot_reenable_play() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.protected");
        let store = Store::new(path.clone());
        let initial = store.create_local_workspace(None).unwrap();
        let zip = |value: Value| {
            let raw = crate::settings_backup::encode(&map(&[(TASKS, value)])).unwrap();
            crate::settings_backup::decode(&raw).unwrap()
        };
        let stopped = store.restore_backup_files(initial.revision.as_deref(),
            &zip(json!({"crossarena":{"dry_run":true}}))).unwrap();
        let revised = store.restore_backup_files(stopped.revision.as_deref(),
            &zip(json!({"crossarena":{"times":3}}))).unwrap();
        let reopened = Store::new(path.clone()).snapshot().unwrap();
        assert_eq!(reopened.revision, revised.revision);
        assert_eq!(reopened.params["crossarena"], json!({"times":3,"dry_run":true}));
        let before = fs::read(&path).unwrap();
        let blocked = zip(json!({"bag":{"pages":3},"crossarena":{"times":4,"dry_run":false}}));
        let revision = reopened.revision.as_deref();
        assert!(store.preview_backup_restore(revision, &blocked).is_err());
        assert!(store.restore_backup_files(revision, &blocked).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    #[test]
    fn legacy_zip_cannot_reenable_saved_read_only_rewards() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.protected");
        let store = Store::new(path.clone());
        let initial = store.create_local_workspace(None).unwrap();
        let mut preview = Map::new();
        for task in ["sign", "mail", "online", "dramabox", "ts"] {
            preview.insert(task.to_owned(), json!({"dry_run":true}));
        }
        let archived = |tasks: Value| {
            let zip = crate::settings_backup::encode(&map(&[(TASKS, tasks)])).unwrap();
            crate::settings_backup::decode(&zip).unwrap()
        };
        let saved = store.restore_backup_files(initial.revision.as_deref(), &archived(preview.into())).unwrap();
        let before = fs::read(&path).unwrap();
        for task in ["sign", "mail", "online", "dramabox", "ts"] {
            assert_eq!(saved.params[task]["dry_run"], true);
            let blocked = archived(json!({"bag":{"pages":3},(task):{"dry_run":false}}));
            let revision = saved.revision.as_deref();
            let error = store.preview_backup_restore(revision, &blocked).unwrap_err();
            assert!(error.contains("只查看"), "{error}");
            assert_eq!(store.restore_backup_files(revision, &blocked).unwrap_err(), error);
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }
    #[test]
    fn stonedun_local_workspace_paid_switch_cannot_be_enabled_by_settings_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().join("settings.protected"));
        let zip = map(&[(TASKS, json!({"stonedun":{"allow_local_paid":true}}))]);
        assert!(store.preview_backup_restore(None, &zip).is_err());
        assert!(store.restore_backup_files(None, &zip).is_err());
        assert!(!store.path.exists());
        let workspace = store.create_local_workspace(None).unwrap();
        let before = fs::read(&store.path).unwrap();
        assert_eq!(workspace.params["stonedun"][stonedun::LOCAL_PAID], false);
        assert!(store.preview_backup_restore(workspace.revision.as_deref(), &zip).is_err());
        assert!(store.restore_backup_files(workspace.revision.as_deref(), &zip).is_err());
        assert_eq!(fs::read(&store.path).unwrap(), before);
        let saved = store.save_task(workspace.revision.as_deref(), "stonedun",
            json!({"allow_local_paid":true})).unwrap();
        assert_eq!(saved.params["stonedun"][stonedun::LOCAL_PAID], true);
        assert_eq!(saved.params["stonedun"]["star_full"], workspace.params["stonedun"]["star_full"]);
    }

    #[test]
    fn battlepass_local_workspace_paid_switch_cannot_be_enabled_by_settings_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().join("settings-v1.protected"));
        let workspace = store.create_local_workspace(None).unwrap();
        let before = fs::read(&store.path).unwrap();
        let zip = map(&[(TASKS, json!({"battlepass":{
            "unlock_profitable":true,"max_unlock_cost":222,"_workspace_junior_unlock_cap":222
        }}))]);
        assert!(store.preview_backup_restore(workspace.revision.as_deref(), &zip).is_err());
        assert!(store.restore_backup_files(workspace.revision.as_deref(), &zip).is_err());
        assert_eq!(fs::read(&store.path).unwrap(), before);
    }

    #[test]
    fn settings_backup_semantic_preview_is_read_only_and_rejects_unrestorable_zip(){
        let tmp=tempfile::tempdir().unwrap();
        let store=Store::new(tmp.path().join("settings-v1.protected"));
        let allowed=map(&[(DESKTOP,json!({"schema":1,"close_to_tray":false,"prevent_sleep":true}))]);
        store.preview_backup_restore(None,&allowed).unwrap();
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(),0);

        let initial=store.restore_backup_files(None,&allowed).unwrap();
        let revision=initial.revision.as_deref();
        let before=fs::read(&store.path).unwrap();
        let entries=fs::read_dir(tmp.path()).unwrap().count();
        let candidate=map(&[(DESKTOP,desktop::defaults()),(WHITELIST,json!({"rids":[["19","ns_300"]]}))]);
        store.preview_backup_restore(revision,&candidate).unwrap();
        let mut blocked=candidate.clone();
        blocked.extend(map(&[(TASKS,json!({"recruit":{"allow_gold":true}}))]));
        let error=store.preview_backup_restore(revision,&blocked).unwrap_err();
        assert_eq!(store.restore_backup_files(revision,&blocked).unwrap_err(),error);
        assert_eq!(fs::read(&store.path).unwrap(),before);
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(),entries);

        let restored=store.restore_backup_files(revision,&candidate).unwrap();
        assert!(!store.desktop_preferences().unwrap().options.prevent_sleep);
        assert_ne!(restored.revision,initial.revision);
        assert!(store.preview_backup_restore(revision,&candidate).is_err());
    }
    #[test]
    fn settings114_backup_store_defaults_are_not_saved_until_restore_and_native_extras_survive(){
        let tmp=tempfile::tempdir().unwrap();let store=Store::new(tmp.path().join("settings.protected"));
        assert!(store.backup_files(None).is_err());
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(),0);
        let stamp=store.restore_backup_files(None,&map(&[(DESKTOP,desktop::defaults())])).unwrap();
        assert!(stamp.revision.is_some() && store.path.is_file());
        let old=tmp.path().join("old");fs::create_dir(&old).unwrap();
        fs::write(old.join(TASKS),b"{}").unwrap();
        fs::write(old.join(DESKTOP),br#"{"schema":1,"close_to_tray":true,"prevent_sleep":false,"future":{"zero":0,"flag":false}}"#).unwrap();
        let stamp=store.import_folder(stamp.revision.as_deref(),&old).unwrap();
        let next=store.restore_backup_files(stamp.revision.as_deref(),&map(&[(DESKTOP,json!({"schema":1,"close_to_tray":false,"prevent_sleep":false}))])).unwrap();
        assert_eq!(document(&store)["desktop"]["future"],json!({"zero":0,"flag":false}));
        assert!(store.backup_files(next.revision.as_deref()).is_err(),"old ZIP schema cannot represent unknown desktop fields");
    }
    #[test]
    fn settings114_backup_store_exports_current_edits_and_original_bytes_then_restores_one_document(){
        let tmp=tempfile::tempdir().unwrap();
        let absent=Store::new(tmp.path().join("absent/settings-v1.protected"));
        assert!(absent.backup_files(None).is_err());assert!(!tmp.path().join("absent").exists());
        let old=tmp.path().join("old");
        fs::create_dir(&old).unwrap();
        let orig=b"\xef\xbb\xbf{\"bag\":{\"pages\":2,\"future\":false}}";
        let white=br#"{"enabled":true,"names":[],"future":0}"#;
        fs::write(old.join(TASKS),orig).unwrap();fs::write(old.join(WHITELIST),white).unwrap();
        fs::write(old.join(DESKTOP),br#"{"schema":1,"close_to_tray":true,"prevent_sleep":false}"#).unwrap();
        let store=Store::new(tmp.path().join("settings.protected"));
        let imported=store.import_folder(None,&old).unwrap();
        let files=store.backup_files(imported.revision.as_deref()).unwrap();
        assert_eq!(files[TASKS],orig);assert_eq!(files[WHITELIST],white);
        let original_whitelist=map(&[(WHITELIST,source_files::object(white).unwrap())]);
        assert_eq!(store.restore_backup_files(imported.revision.as_deref(),&original_whitelist).unwrap().revision,imported.revision);
        let before=document(&store);
        let mut changed=files.clone();changed.insert(TASKS.into(),br#"{"bag":{"pages":1,"future":false}}"#.to_vec());
        changed.insert(DESKTOP.into(),br#"{"schema":1,"close_to_tray":false,"prevent_sleep":false}"#.to_vec());
        let stamp=store.restore_backup_files(imported.revision.as_deref(),&changed).unwrap();
        let reopened=Store::new(store.path.clone());
        assert_eq!(reopened.snapshot().unwrap().params["bag"]["pages"],1);
        assert!(!reopened.desktop_preferences().unwrap().options.close_to_tray);
        assert_eq!(source_files::object(&reopened.backup_files(stamp.revision.as_deref()).unwrap()[TASKS]).unwrap(),json!({"bag":{"pages":1,"future":false}}));
        assert_eq!(reopened.restore_backup_files(stamp.revision.as_deref(),&changed).unwrap().revision,stamp.revision);
        let after=document(&store);
        for key in ["archive","legacySource","stonedunImport","dispatchSavedEdits","recruitSavedCare","workspace","selected","presets"]{assert_eq!(before[key],after[key],"{key}");}
        assert_eq!(fs::read(old.join(TASKS)).unwrap(),orig);assert_eq!(fs::read(old.join(WHITELIST)).unwrap(),white);
        assert!(!old.join("diamond_spending.sqlite3").exists());
    }
    #[test]
    fn settings114_backup_store_mixed_stale_spending_and_invalid_whitelist_leave_prior_bytes(){
        let tmp=tempfile::tempdir().unwrap();let store=Store::new(tmp.path().join("settings.protected"));
        let good=map(&[(DESKTOP,desktop::defaults())]);
        let mut changed_care=care::defaults();changed_care["monitor"]["max_interval_min"]=15.into();
        let mut initial=good.clone();initial.extend(map(&[(CARE,changed_care.clone())]));
        let current=store.restore_backup_files(None,&initial).unwrap();
        assert_eq!(store.snapshot().unwrap().care,changed_care);
        let bytes=fs::read(&store.path).unwrap();
        let raw=store.backup_files(current.revision.as_deref()).unwrap();
        assert_eq!(source_files::object(&raw[CARE]).unwrap(),changed_care);
        let mut spend=changed_care.clone();spend["spending"]["day_limit"]=9999.into();
        for (k,bad) in [(WHITELIST,json!({"enabled":false,"rids":["not a valid role"]})),(CARE,spend),
            (TASKS,json!({"resources":{"show_zero":1}})),(TASKS,json!({"recruit":{"allow_gold":true}})),
            (TASKS,json!({"resources":{"show_zero":false,"new_hidden":true}}))] {
            let mut mixed=map(&[(DESKTOP,json!({"schema":1,"close_to_tray":false,"prevent_sleep":true}))]);
            mixed.extend(map(&[(k,bad)]));
            assert!(store.restore_backup_files(current.revision.as_deref(),&mixed).is_err(),"{k}");
            assert_eq!(fs::read(&store.path).unwrap(),bytes);
        }
        assert!(store.restore_backup_files(None,&good).is_err());
        assert!(store.backup_files(None).is_err());
        assert_eq!(fs::read(&store.path).unwrap(),bytes);
    }

    #[test]
    fn settings_backup_care_preferences_restore_without_reauthorizing_spending() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("legacy");
        fs::create_dir(&source).unwrap();
        fs::write(source.join(TASKS), b"{}").unwrap();
        let mut original = care::defaults();
        original["spending"]["day_limit"] = 300.into();
        original["spending"]["categories"]["other"] = 100.into();
        let original_bytes = serde_json::to_vec(&original).unwrap();
        fs::write(source.join(CARE), &original_bytes).unwrap();
        let store = Store::new(tmp.path().join("settings-v1.protected"));
        let imported = store.import_folder(None, &source).unwrap();
        let role = "ab".repeat(32);
        let policy = |scope: &str, revision: Option<&str>| {
            let doc = decode(read(&store.path).unwrap().as_deref().map(Vec::as_slice)).unwrap();
            recruit_policy::Captured::capture(&doc, &store.path, revision)
                .unwrap().select(scope).unwrap().unwrap()
        };
        let raw_before = policy(&role, imported.revision.as_deref());
        assert_eq!(raw_before.kind(), recruit_policy::OriginKind::RawImport);
        let mut incoming = imported.care;
        incoming["monitor"]["max_interval_min"] = 41.into();
        let first = store.restore_backup_files(imported.revision.as_deref(), &map(&[(CARE, incoming)]))
            .unwrap();
        assert_eq!(first.care["monitor"]["max_interval_min"], 41);
        assert!(document(&store).get("recruitSavedCare").is_none());
        let raw_after = policy(&role, first.revision.as_deref());
        assert_eq!(raw_after.kind(), raw_before.kind());
        assert_eq!(raw_after.policy_sha256(), raw_before.policy_sha256());

        let mut role_settings = original;
        role_settings["spending"]["day_limit"] = 200.into();
        role_settings["spending"]["categories"]["other"] = 60.into();
        let saved = store.save_care(first.revision.as_deref(), Some(&role), role_settings).unwrap();
        let prior = document(&store);
        let explicit_before = policy(&role, saved.revision.as_deref());
        assert_eq!(explicit_before.kind(), recruit_policy::OriginKind::ExplicitGuiSave);
        let mut incoming = saved.care.clone();
        incoming["roles"][role.as_str()]["daily"]["time"] = "02:35".into();
        incoming["roles"][role.as_str()]["dispatch"]["interval_min"] = 23.into();
        let files = map(&[(CARE, incoming)]);
        let protected_before = fs::read(&store.path).unwrap();
        store.preview_backup_restore(saved.revision.as_deref(), &files).unwrap();
        assert_eq!(fs::read(&store.path).unwrap(), protected_before);
        let second = store.restore_backup_files(saved.revision.as_deref(), &files).unwrap();
        assert_eq!(second.care["roles"][role.as_str()]["daily"]["time"], "02:35");
        let mut dispatch = saved.care["roles"][role.as_str()]["dispatch"].clone();
        dispatch["interval_min"] = 23.into();
        assert_eq!(second.care["roles"][role.as_str()]["dispatch"], dispatch);
        let explicit_after = policy(&role, second.revision.as_deref());
        assert_eq!(explicit_after.kind(), explicit_before.kind());
        assert_eq!(explicit_after.raw_spending(), explicit_before.raw_spending());
        assert_eq!(explicit_after.policy_sha256(), explicit_before.policy_sha256());
        let after = document(&store);
        for key in ["intents", "archiveSha256", "source", "clearedRoles"] {
            assert_eq!(after["recruitSavedCare"][key], prior["recruitSavedCare"][key]);
        }
        for key in ["row", "archiveSha256", "legacyPresetFields"] {
            assert_eq!(after["dispatchSavedEdits"][key], prior["dispatchSavedEdits"][key]);
        }
        assert_eq!(fs::read(source.join(CARE)).unwrap(), original_bytes);
        let protected_after = fs::read(&store.path).unwrap();
        let mut changed_budget = second.care.clone();
        changed_budget["roles"][role.as_str()]["spending"]["day_limit"] = 900.into();
        let mut changed_dispatch = second.care.clone();
        let enabled = changed_dispatch["dispatch"]["enabled"].as_bool().unwrap();
        changed_dispatch["dispatch"]["enabled"] = (!enabled).into();
        let mut changed_gem = second.care.clone();
        let enabled = changed_gem["gem"]["enabled"].as_bool().unwrap();
        changed_gem["gem"]["enabled"] = (!enabled).into();
        let mut changed_target = second.care.clone();
        changed_target["roles"][role.as_str()]["gem"]["target_name"] = "another-fixture-role".into();
        let mut changed_roles = second.care;
        changed_roles["roles"] = json!({});
        for rejected in [changed_budget, changed_dispatch, changed_gem, changed_target, changed_roles] {
            let files = map(&[(CARE, rejected)]);
            assert!(store.preview_backup_restore(second.revision.as_deref(), &files).is_err());
            assert!(store.restore_backup_files(second.revision.as_deref(), &files).is_err());
            assert_eq!(fs::read(&store.path).unwrap(), protected_after);
        }
    }

    #[test]
    fn restored_whitelist_applies_to_all_selectors_and_display_on_a_fresh_store(){
        use super::super::{arena_team,crossarena,crossladder,elitematch,gemrealm,owned_role_bindings};
        use crate::{accounts::{Binding, NewAccount}, login::Channel};

        let tmp=tempfile::tempdir().unwrap();
        let path=tmp.path().join("settings-v1.protected");
        let store=Store::new(path.clone());
        let account_path=tmp.path().join("accounts-v1.json");
        let mut account=NewAccount::temporary("fixture".into(),"fixture-password".into(),Channel::H365);
        account.binding=Some(Binding{rid:42,server_id:"ns_300".into(),name:"Own".into()});
        crate::accounts::Store::new(account_path.clone()).add(None,account).unwrap();
        let account_before=fs::read(&account_path).unwrap();
        let ledger=tmp.path().join("diamond_spending.sqlite3");
        fs::write(&ledger,b"unrelated original ledger").unwrap();

        let whitelist=json!({"enabled":true,"auto_from_roles":false,"names":["Protected"],"name_keywords":[],"rids":[[19,"ns_300"],{"rid":20,"srv_id":"ns_300"},21]});
        let target=json!({"rid":17,"srv_id":"ns_300","name":"Protected"});
        let stranger=json!({"rid":18,"srv_id":"ns_300","name":"Stranger"});
        let protected_id=json!({"rid":19,"srv_id":"ns_300","name":"Different Name"});
        let old=crossarena::Original::capture(&store,None,None).unwrap();
        assert!(old.allowed(&target).unwrap());
        let mut incoming=whitelist.clone();
        incoming["rids"][0][0]=json!("19");
        incoming["rids"][1]["rid"]=json!(" 20 ");
        let encoded=crate::settings_backup::encode(&map(&[(WHITELIST,incoming)])).unwrap();
        let files=crate::settings_backup::decode(&encoded).unwrap();
        let restored=store.restore_backup_files(None,&files).unwrap();
        assert!(old.current().is_err(),"an already captured plan may not adopt a restored list");
        let store=Store::new(path);
        let revision=restored.revision.as_deref();
        assert_eq!(store.snapshot().unwrap().revision.as_deref(),revision);
        assert!(store.legacy_source().unwrap().is_none());
        let bindings=owned_role_bindings::Bindings::capture(&store).unwrap();
        let cross=crossarena::Original::capture(&store,revision,None).unwrap();
        let ladder=crossladder::Original::capture(&store,revision,None,bindings.clone()).unwrap();
        let team=arena_team::Original::capture(&store,revision,None,bindings.clone()).unwrap();
        let elite=elitematch::Original::capture(&store,revision,None,bindings.clone()).unwrap();
        let gem=gemrealm::Original::capture(&store,revision,None,bindings).unwrap();
        for candidate in [cross.allowed(&protected_id),ladder.allowed(&protected_id),team.allowed(&protected_id),
            elite.allowed(&protected_id),gem.allowed(&protected_id)]{
            assert!(!candidate.unwrap(),"the legacy string RID must protect the same target");
        }
        for (protected,unrelated,evidence) in [
            (cross.allowed(&target),cross.allowed(&stranger),cross.evidence()),
            (ladder.allowed(&target),ladder.allowed(&stranger),ladder.evidence()),
            (team.allowed(&target),team.allowed(&stranger),team.evidence()),
            (elite.allowed(&target),elite.allowed(&stranger),elite.evidence()),
            (gem.allowed(&target),gem.allowed(&stranger),gem.evidence()),
        ]{
            assert!(!protected.unwrap());
            assert!(unrelated.unwrap());
            assert_eq!(evidence["whitelistSha256"],digest(&serde_json::to_vec(&whitelist).unwrap()));
            assert_eq!(evidence["grantsWire"],false);
        }
        let exported=store.backup_files(revision).unwrap();
        assert_eq!(source_files::object(&exported[WHITELIST]).unwrap(),whitelist);
        assert_eq!(source_files::object(&exported[DESKTOP]).unwrap(),desktop::defaults());
        assert_eq!(store.restore_backup_files(revision,&files).unwrap().revision,restored.revision);
        assert_eq!(fs::read(&account_path).unwrap(),account_before);
        assert_eq!(fs::read(&ledger).unwrap(),b"unrelated original ledger");
    }

    #[test]
    fn restored_whitelist_normalizes_string_ids_even_when_zip_matches_bound_source(){
        use super::super::{arena_team,crossarena,crossladder,elitematch,gemrealm,owned_role_bindings};
        use crate::{accounts::{Binding, NewAccount}, login::Channel};

        let tmp=tempfile::tempdir().unwrap();
        let source=tmp.path().join("legacy");
        fs::create_dir(&source).unwrap();
        fs::write(source.join(TASKS),b"{}").unwrap();
        let raw=br#"{"enabled":true,"auto_from_roles":false,"name_keywords":[],"rids":[["19","ns_300"],{"rid":" 20 ","srv_id":"ns_300"}]}"#;
        fs::write(source.join(WHITELIST),raw).unwrap();
        let path=tmp.path().join("settings-v1.protected");
        let store=Store::new(path.clone());
        let account_path=tmp.path().join("accounts-v1.json");
        let mut account=NewAccount::temporary("fixture".into(),"fixture-password".into(),Channel::H365);
        account.binding=Some(Binding{rid:42,server_id:"ns_300".into(),name:"Own".into()});
        crate::accounts::Store::new(account_path.clone()).add(None,account).unwrap();
        let account_before=fs::read(&account_path).unwrap();
        let imported=store.import_folder(None,&source).unwrap();
        let original_revision=imported.revision.as_deref();
        let before=fs::read(&path).unwrap();
        let files=store.backup_files(original_revision).unwrap();
        assert_eq!(files[WHITELIST],raw);
        let files=crate::settings_backup::decode(&crate::settings_backup::encode(&files).unwrap()).unwrap();
        store.preview_backup_restore(original_revision,&files).unwrap();
        assert_eq!(fs::read(&path).unwrap(),before);
        let restored=store.restore_backup_files(original_revision,&files).unwrap();
        assert_ne!(restored.revision,imported.revision);
        assert!(store.restore_backup_files(original_revision,&files).is_err());

        let reopened=Store::new(path);
        let revision=restored.revision.as_deref();
        let source=reopened.legacy_source().unwrap().unwrap();
        let bindings=owned_role_bindings::Bindings::capture(&reopened).unwrap();
        let cross=crossarena::Original::capture(&reopened,revision,Some(&source)).unwrap();
        let ladder=crossladder::Original::capture(&reopened,revision,Some(&source),bindings.clone()).unwrap();
        let team=arena_team::Original::capture(&reopened,revision,Some(&source),bindings.clone()).unwrap();
        let elite=elitematch::Original::capture(&reopened,revision,Some(&source),bindings.clone()).unwrap();
        let gem=gemrealm::Original::capture(&reopened,revision,Some(&source),bindings).unwrap();
        for id in [19,20] {
            let target=json!({"rid":id,"srv_id":"ns_300","name":"Fixture"});
            for allowed in [cross.allowed(&target),ladder.allowed(&target),team.allowed(&target),
                elite.allowed(&target),gem.allowed(&target)] {
                assert!(!allowed.unwrap(),"restored RID {id} must be excluded");
            }
        }
        let exported=reopened.backup_files(revision).unwrap();
        assert_eq!(source_files::object(&exported[WHITELIST]).unwrap()["rids"],json!([[19,"ns_300"],{"rid":20,"srv_id":"ns_300"}]));
        assert_eq!(reopened.restore_backup_files(revision,&files).unwrap().revision,restored.revision);
        assert_eq!(fs::read(source.join(WHITELIST)).unwrap(),raw);
        assert_eq!(fs::read(account_path).unwrap(),account_before);
    }

    #[test]
    fn restored_whitelist_leaves_bound_files_untouched_and_survives_sparse_restore_and_transfer(){
        let root=tempfile::tempdir().unwrap();
        let source=tempfile::tempdir().unwrap();
        let old=br#"{"names":["Legacy"],"name_keywords":[]}"#;
        let legacy_file=source.path().join(WHITELIST);
        fs::write(&legacy_file,old).unwrap();
        fs::write(source.path().join(TASKS),b"{}").unwrap();
        let store=Store::new(root.path().join("settings-v1.protected"));
        let imported=store.import_folder(None,source.path()).unwrap();
        assert_eq!(store.backup_files(imported.revision.as_deref()).unwrap()[WHITELIST],old);
        let latest=map(&[(WHITELIST,json!({"enabled":false,"names":["Restored"]}))]);
        let restored=store.restore_backup_files(imported.revision.as_deref(),&latest).unwrap();
        assert_eq!(fs::read(&legacy_file).unwrap(),old);
        fs::write(&legacy_file,b"{corrupt older whitelist").unwrap();
        let cross=super::super::crossarena::Original::capture(&store,restored.revision.as_deref(),
            store.legacy_source().unwrap().as_deref()).unwrap();
        assert!(cross.allowed(&json!({"rid":22,"srv_id":"ns_300","name":"Restored"})).unwrap());
        assert_eq!(store.backup_files(restored.revision.as_deref()).unwrap()[WHITELIST], latest[WHITELIST]);
        assert_eq!(fs::read(&legacy_file).unwrap(),b"{corrupt older whitelist");
        fs::write(&legacy_file,old).unwrap();

        let sparse=map(&[(DESKTOP,json!({"schema":1,"close_to_tray":false,"prevent_sleep":true}))]);
        let changed=store.restore_backup_files(restored.revision.as_deref(),&sparse).unwrap();
        assert_eq!(store.backup_files(changed.revision.as_deref()).unwrap()[WHITELIST],latest[WHITELIST]);

        let packed=super::super::migration_transfer::capture(&store,changed.revision.as_deref()).unwrap();
        let dest=tempfile::tempdir().unwrap();
        let dest_source=dest.path().join("legacy");
        fs::create_dir(&dest_source).unwrap();
        fs::write(dest_source.join(TASKS),b"{}").unwrap();
        fs::write(dest_source.join(WHITELIST),old).unwrap();
        let dest_file=dest.path().join("settings-v1.protected");
        let received=super::super::migration_transfer::install(&dest_file,&dest_source,&packed).unwrap();
        assert_eq!(Store::new(dest_file).backup_files(Some(&received)).unwrap()[WHITELIST],latest[WHITELIST]);
        assert_eq!(fs::read(dest_source.join(WHITELIST)).unwrap(),old);
        assert_eq!(fs::read(legacy_file).unwrap(),old);
    }
}
