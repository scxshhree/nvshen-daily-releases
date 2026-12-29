//! A single protected parameter undo, never a source or account switch.
use super::*;

const MAX_ROWS:usize=1000;
const MAX_UNDO_BYTES:usize=512*1024;

#[derive(Clone,Deserialize,Serialize)]
#[serde(tag="presence",content="value",rename_all="camelCase",deny_unknown_fields)]
enum Before {Missing, Saved(Value)}
impl Before{
    fn new(value:Option<&Value>)->Self{value.cloned().map_or(Self::Missing,Self::Saved)}
    fn value(&self)->Option<&Value>{match self{Self::Missing=>None,Self::Saved(v)=>Some(v)}}
}
#[derive(Clone,Deserialize,Serialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct Change{before:Before,after_sha:String}
#[derive(Clone,Deserialize,Serialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct Dispatch{before:Option<dispatch_saved_edits::Saved>,scope_sha:String}
#[derive(Clone,Deserialize,Serialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub(super) struct Undo{name:String,rows:BTreeMap<String,Change>,dispatch:Option<Dispatch>}
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct Summary{pub name:String,pub changed_tasks:usize}

fn hash(value:&impl Serialize)->Result<String>{
    Ok(digest(&serde_json::to_vec(value).map_err(|_|storage_error())?))
}
fn row_hash(value:Option<&Value>)->Result<String>{
    match value{None=>Ok(digest(b"absent")),Some(value)=>hash(&("present",value))}
}
fn dispatch_scope(doc:&Document)->Result<String>{
    hash(&(&doc.legacy_source,&doc.archive,&doc.care,&doc.dispatch_saved_edits))
}
fn valid_hash(value:&str)->bool{value.len()==64&&value.bytes().all(|v|v.is_ascii_hexdigit())}
fn validate(undo:&Undo)->Result<()>{
    if undo.name.trim().is_empty() || undo.name.len()>512 || undo.rows.is_empty() || undo.rows.len()>MAX_ROWS
        || undo.rows.iter().any(|(k,v)|k.is_empty()||k.len()>512||!valid_hash(&v.after_sha))
        || undo.rows.contains_key("dispatch")!=undo.dispatch.is_some()
        || undo.dispatch.as_ref().is_some_and(|v|!valid_hash(&v.scope_sha))
        || serde_json::to_vec(undo).map_err(|_|storage_error())?.len()>MAX_UNDO_BYTES{
        return Err("日常方案撤销记录无效或过大，原设置未覆盖".into());
    }
    Ok(())
}
pub(super) fn summary(undo:&Option<Undo>)->Result<Option<Summary>>{
    undo.as_ref().map(|undo|{validate(undo)?;Ok(Summary{name:undo.name.clone(),changed_tasks:undo.rows.len()})}).transpose()
}
pub(super) struct Capture{name:String,before:BTreeMap<String,Before>,dispatch:Option<dispatch_saved_edits::Saved>}
impl Capture{
    pub(super) fn new(doc:&Document,preset:&Preset)->Result<Self>{
        if preset.params.len()>MAX_ROWS{return Err("日常方案参数过多，未套用".into());}
        if preset.params.contains_key("dispatch"){dispatch_saved_edits::verify(doc)?;}
        let before=preset.params.keys().map(|k|(k.clone(),Before::new(doc.params.get(k)))).collect();
        Ok(Self{name:preset.name.clone(),before,dispatch:doc.dispatch_saved_edits.clone()})
    }
    pub(super) fn finish(self,doc:&mut Document,preset_key:&str)->Result<()>{
        let mut rows=BTreeMap::new();
        for (key,before) in self.before{
            let after=doc.params.get(&key);
            let after_sha=row_hash(after)?;
            if row_hash(before.value())?!=after_sha{rows.insert(key,Change{before,after_sha});}
        }
        let dispatch=if let Some(change)=rows.get("dispatch"){
            dispatch_saved_edits::record_preset(doc,preset_key,change.before.value())?;
            Some(Dispatch{before:self.dispatch,scope_sha:dispatch_scope(doc)?})
        } else {None};
        doc.daily_preset_undo=if rows.is_empty(){None}else{
            let undo=Undo{name:self.name,rows,dispatch};validate(&undo)?;Some(undo)
        };
        Ok(())
    }
}
impl Store{
    pub fn revert_preset(&self,revision:Option<&str>)->Result<Snapshot>{
        self.update(revision,|doc|{
            let undo=doc.daily_preset_undo.take().ok_or("没有可撤销的日常方案参数")?;
            validate(&undo)?;
            for (key,change) in &undo.rows{
                if row_hash(doc.params.get(key))?!=change.after_sha{
                    return Err(format!("{key} 在套用后已修改，未撤销任何参数"));
                }
            }
            if let Some(dispatch)=&undo.dispatch{
                dispatch_saved_edits::verify(doc)?;
                if dispatch_scope(doc)?!=dispatch.scope_sha{
                    return Err("派遣设置或来源已变化，未撤销任何参数".into());
                }
            }
            for (key,change) in undo.rows{match change.before{
                Before::Missing=>{doc.params.remove(&key);}
                Before::Saved(value)=>{doc.params.insert(key,value);}
            }}
            if let Some(dispatch)=undo.dispatch{
                doc.dispatch_saved_edits=dispatch.before;
                dispatch_saved_edits::verify(doc)?;
            }
            Ok(())
        })
    }
}

#[cfg(all(test,windows))]
mod tests{
    use super::*;
    fn saved(path:&Path)->(Store,Snapshot){
        let store=Store::new(path.to_owned());let snap=store.snapshot().unwrap();(store,snap)
    }
    fn read_doc(store:&Store)->Document{
        let raw=read(&store.path).unwrap();decode(raw.as_deref().map(Vec::as_slice)).unwrap()
    }
    #[test]
    #[ignore = "compares real legacy daily preset against isolated native settings"]
    fn preset122_daily_apply_and_revert_match_original() {
        let reference = PathBuf::from(std::env::var_os("NVSHEN_DAILY122_REFERENCE").unwrap());
        let expected: Value = serde_json::from_slice(&fs::read(reference.join("expected.json")).unwrap()).unwrap();
        let source = reference.join("native-source");
        let original = fs::read(source.join("task_params.json")).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("settings.protected");
        let store = Store::new(path.clone());
        let imported = store.import_folder(None, &source).unwrap();
        let before = read_doc(&store);
        let applied = store.apply_preset(imported.revision.as_deref(), "preset2").unwrap();
        let after = read_doc(&store);
        let mut count = 0;
        for (task, fields) in expected.as_object().unwrap() {
            for (key, field) in fields.as_object().unwrap() {
                assert_eq!(after.params[task].get(key), Some(field), "{task}.{key}");
                count += 1;
            }
        }
        assert_eq!(count, 28);
        assert_dispatch_plan(&store, &source, &applied, true, 3);
        let reopened = Store::new(path);
        let reverted = reopened.revert_preset(applied.revision.as_deref()).unwrap();
        assert_eq!(reverted.selected, applied.selected);
        let restored = read_doc(&reopened);
        assert_eq!(restored.params, before.params);
        assert_eq!(restored.archive, before.archive);
        assert_eq!(restored.care, before.care);
        assert_eq!(fs::read(source.join("task_params.json")).unwrap(), original);
        assert!(reverted.daily_preset_undo.is_none());
    }
    fn assert_dispatch_plan(store:&Store,source:&Path,snap:&Snapshot,only_diamond:bool,refresh_max:u32){
        use crate::dispatch_plan::{Entry,RoleBinding};
        use super::super::dispatch_plan::Original;
        let source=source.canonicalize().unwrap();
        let original=Original::capture_at_load(store,snap.revision.as_deref(),Some(&source)).unwrap();
        let role=RoleBinding::new("preset122-fixture","gjx",7,"ns_300").unwrap();
        let plan=original.plan(role,Entry::Manual,None).unwrap();
        assert_eq!(plan.options().only_diamond,only_diamond);
        assert_eq!(plan.options().refresh_maximum,refresh_max);
        assert!(plan.options().stop_on_coin);
    }
    #[test]
    fn preset122_dispatch_hidden_deltas_require_the_selected_archived_preset(){
        let dir=tempfile::tempdir().unwrap();
        let source=dir.path().join("legacy");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"),br#"{"dispatch":{"refresh_max":0,"opaque":null}}"#).unwrap();
        fs::write(source.join("daily_presets.json"),br#"{
            "legacy":{"tasks":["dispatch"],"params":{"dispatch":{"only_diamond":false,"max_refresh":12,"refresh_max":3}}},
            "malformed":{"params":{"dispatch":{"only_diamond":"false","max_refresh":-1}}},
            "unknown":{"params":{"dispatch":{"opaque":false}}}
        }"#).unwrap();
        let (store,_)=saved(&dir.path().join("settings.protected"));
        let imported=store.import_folder(None,&source).unwrap();
        let with_forged=store.update(imported.revision.as_deref(),|doc|{
            doc.presets.insert("unarchived".into(),doc.presets["legacy"].clone());
            Ok(())
        }).unwrap();
        let bytes=fs::read(&store.path).unwrap();
        for key in ["unarchived","malformed","unknown"] {
            assert!(store.apply_preset(with_forged.revision.as_deref(),key).is_err(),"{key}");
            assert_eq!(fs::read(&store.path).unwrap(),bytes);
        }
        assert!(store.save_task(with_forged.revision.as_deref(),"dispatch",json!({"max_refresh":12})).is_err());
        assert_eq!(fs::read(&store.path).unwrap(),bytes);
        let applied=store.apply_preset(with_forged.revision.as_deref(),"legacy").unwrap();
        assert_dispatch_plan(&store,&source,&applied,false,3);
        let copied=store.save_preset(applied.revision.as_deref(),"Copy".into()).unwrap();
        let key=copied.presets.iter().find(|(_,preset)|preset.name=="Copy").unwrap().0;
        assert!(serde_json::to_value(&copied).unwrap()["presets"][key].get("dispatchOrigin").is_none());
        let restored=store.revert_preset(copied.revision.as_deref()).unwrap();
        assert_dispatch_plan(&store,&source,&restored,true,0);
        assert_eq!(read_doc(&store).params["dispatch"],json!({"refresh_max":0,"opaque":null}));
        let replayed=store.apply_preset(restored.revision.as_deref(),key).unwrap();
        assert_dispatch_plan(&store,&source,&replayed,false,3);
    }
    fn setup(store:&Store)->Snapshot{
        store.update(None,|doc|{
            doc.params.insert("date".into(),json!({"times":1,"opaque":{"flag":false,"count":0,"field":null}}));
            doc.params.insert("extra_null".into(),Value::Null);
            doc.presets.insert("A".into(),Preset{name:"Preset A".into(),tasks:vec!["date".into()],dispatch_origin:None,params:BTreeMap::from([
                ("date".into(),json!({"times":3})),("extra_missing".into(),json!({"count":0})),
            ])});
            doc.presets.insert("B".into(),Preset{name:"Preset B".into(),tasks:vec!["goldtouch".into()],dispatch_origin:None,params:BTreeMap::from([
                ("goldtouch".into(),json!({"dry_run":true})),
            ])});
            doc.presets.insert("noop".into(),Preset{name:"Select Only".into(),tasks:vec!["resources".into()],params:BTreeMap::new(),dispatch_origin:None});
            Ok(())
        }).unwrap()
    }
    #[test]
    fn preset_parameters_only_preserves_selection_order_and_undo() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.protected");
        let (store, _) = saved(&file);
        let initial = setup(&store);
        let initial = store.create_local_workspace(initial.revision.as_deref()).unwrap();
        let initial = store.update(initial.revision.as_deref(), |doc| {
            doc.selected = vec!["sign".into(), "resources".into()];
            doc.presets.get_mut("A").unwrap().tasks = vec!["date".into(), "guildrace".into(), "goldtouch".into(), "date".into()];
            Ok(())
        }).unwrap();
        let applied = store.apply_preset_parameters(initial.revision.as_deref(), "A").unwrap();
        assert_eq!(applied.selected, initial.selected);
        assert_eq!(applied.presets["A"].tasks, ["date", "guildrace", "goldtouch", "date"]);
        let sequence = ["date".into(), "goldtouch".into(), "date".into()];
        applied.require_preset_run(applied.revision.as_deref(), "A", &sequence).unwrap();
        assert!(crate::ordered_preset_plan(&sequence).unwrap().runnable);
        assert!(crate::plan(&sequence).is_err());
        assert!(applied.require_preset_run(applied.revision.as_deref(), "A", &sequence[..2]).is_err());
        assert!(applied.require_preset_run(initial.revision.as_deref(), "A", &sequence).is_err());
        assert!(crate::ordered_preset_plan(&applied.presets["A"].tasks).is_err());
        assert_eq!(applied.params["date"]["times"], 3);
        assert_eq!(applied.daily_preset_undo.as_ref().unwrap().name, "Preset A");
        let bytes = fs::read(&file).unwrap();
        assert!(store.apply_preset_parameters(initial.revision.as_deref(), "A").is_err());
        assert_eq!(fs::read(&file).unwrap(), bytes);
        let (reopened, _) = saved(&file);
        let undone = reopened.revert_preset(applied.revision.as_deref()).unwrap();
        assert_eq!(undone.selected, initial.selected);
        assert_eq!(undone.params["date"]["times"], initial.params["date"]["times"]);
    }
    #[test]
    fn preset122_undo_reopens_and_restores_only_changed_rows_without_shifting_selection_or_other_edits(){
        let dir=tempfile::tempdir().unwrap();let file=dir.path().join("settings.protected");let (store,_)=saved(&file);
        let initial=setup(&store);let before=read_doc(&store);
        assert!(before.params.get("extra_missing").is_none());assert_eq!(before.params.get("extra_null"),Some(&Value::Null));
        let applied=store.apply_preset(initial.revision.as_deref(),"A").unwrap();
        let u=applied.daily_preset_undo.as_ref().unwrap();assert_eq!((u.name.as_str(),u.changed_tasks),("Preset A",2));
        let edited=store.save_task(applied.revision.as_deref(),"resources",json!({"show_zero":true})).unwrap();
        let selected=vec!["goldtouch".to_owned()];let prefs=Workspace{dense:false,auto_reconnect:false,full_approval:false};
        let edited=store.save_workspace(edited.revision.as_deref(),prefs.clone(),selected.clone()).unwrap();
        let (reopened,fresh)=saved(&file);assert_eq!(fresh.daily_preset_undo.unwrap().changed_tasks,2);
        let frozen=fs::read(&file).unwrap();
        assert!(reopened.revert_preset(initial.revision.as_deref()).is_err());
        assert_eq!(fs::read(&file).unwrap(),frozen);
        let done=reopened.revert_preset(edited.revision.as_deref()).unwrap();
        let raw=read_doc(&reopened);
        assert_eq!(raw.params.get("date"),before.params.get("date"));
        assert_eq!(raw.params.get("extra_null"),Some(&Value::Null));
        assert!(!raw.params.contains_key("extra_missing"));
        assert_eq!(done.params["resources"]["show_zero"],true);
        assert_eq!(done.selected,selected);assert_eq!(done.workspace,prefs);assert!(done.daily_preset_undo.is_none());
        assert!(reopened.revert_preset(done.revision.as_deref()).is_err());
    }
    #[test]
    fn preset122_protected_undo_distinguishes_a_null_preimage_from_missing(){
        let dir=tempfile::tempdir().unwrap();let (store,_)=saved(&dir.path().join("settings.protected"));
        let snap=store.update(None,|doc|{
            doc.params.insert("explicit_null".into(),Value::Null);
            let preset=Preset{name:"Raw rows fixture".into(),tasks:vec![],dispatch_origin:None,params:BTreeMap::from([
                ("explicit_null".into(),json!({"value":false})),
                ("new_row".into(),json!({"value":false})),
            ])};
            let capture=Capture::new(doc,&preset)?;
            doc.params.extend(preset.params);
            capture.finish(doc,"raw-rows")
        }).unwrap();
        assert_eq!(snap.daily_preset_undo.unwrap().changed_tasks,2);
        let reopened=Store::new(store.path.clone());
        reopened.revert_preset(snap.revision.as_deref()).unwrap();
        let restored=read_doc(&reopened);
        assert_eq!(restored.params.get("explicit_null"),Some(&Value::Null));
        assert!(!restored.params.contains_key("new_row"));
    }
    #[test]
    fn preset122_one_slot_noop_replaces_and_conflict_is_atomic_for_all_rows(){
        let dir=tempfile::tempdir().unwrap();let file=dir.path().join("settings.protected");let (store,_)=saved(&file);
        let initial=setup(&store);
        let a=store.apply_preset(initial.revision.as_deref(),"A").unwrap();
        let touched=store.save_task(a.revision.as_deref(),"date",json!({"times":5})).unwrap();
        let bytes=fs::read(&file).unwrap();assert!(store.revert_preset(touched.revision.as_deref()).is_err());assert_eq!(fs::read(&file).unwrap(),bytes);
        assert_eq!(read_doc(&store).params["extra_missing"]["count"],0);
        let b=store.apply_preset(touched.revision.as_deref(),"B").unwrap();assert_eq!(b.daily_preset_undo.unwrap().name,"Preset B");
        let b_reverted=store.revert_preset(b.revision.as_deref()).unwrap();assert_eq!(b_reverted.selected,vec!["goldtouch"]);
        assert_eq!(read_doc(&store).params["date"]["times"],5);
        let a=store.apply_preset(b_reverted.revision.as_deref(),"A").unwrap();
        let noop=store.apply_preset(a.revision.as_deref(),"noop").unwrap();
        assert_eq!(noop.selected,vec!["resources"]);assert!(noop.daily_preset_undo.is_none());
        assert!(store.revert_preset(noop.revision.as_deref()).is_err());
    }
    #[test]
    fn preset122_dispatch_undo_restores_exact_existing_proof_and_rejects_changed_care(){
        let temp=tempfile::tempdir().unwrap();let source=temp.path().join("legacy");fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"),br#"{"dispatch":{"max_orders":1,"opaque":{"zero":0}}}"#).unwrap();
        fs::write(source.join("daily_presets.json"),br#"{"dispatch-test":{"name":"Dispatch Test","tasks":["dispatch"],"params":{"dispatch":{"max_orders":3}}}}"#).unwrap();
        let (store,_)=saved(&temp.path().join("settings.protected"));
        let imported=store.import_folder(None,&source).unwrap();
        let prior=store.save_task(imported.revision.as_deref(),"dispatch",json!({"max_orders":2})).unwrap();
        let old=read_doc(&store);
        let applied=store.apply_preset(prior.revision.as_deref(),"dispatch-test").unwrap();
        assert_eq!(read_doc(&store).params["dispatch"]["max_orders"],3);
        let reverted=store.revert_preset(applied.revision.as_deref()).unwrap();
        let current=read_doc(&store);
        assert_eq!(current.params["dispatch"],old.params["dispatch"]);
        assert_eq!(serde_json::to_value(&current.dispatch_saved_edits).unwrap(),serde_json::to_value(&old.dispatch_saved_edits).unwrap());
        let reapplied=store.apply_preset(reverted.revision.as_deref(),"dispatch-test").unwrap();
        let mut care=reapplied.care;care["monitor"]["max_interval_min"]=json!(12);
        let next=store.save_care(reapplied.revision.as_deref(),None,care).unwrap();
        let before=fs::read(&store.path).unwrap();assert!(store.revert_preset(next.revision.as_deref()).is_err());
        assert_eq!(fs::read(&store.path).unwrap(),before);
    }
    #[test]
    fn preset122_transfer_omits_dormant_gift_files_and_install_or_legacy_import_discards_undo(){
        let source=tempfile::tempdir().unwrap();let (store,_)=saved(&source.path().join("settings-v1.protected"));
        let initial=store.update(None,|doc|{
            doc.params.get_mut("giftcode").unwrap()["codes_file"]=json!("unowned-undo-only.txt");
            doc.presets.insert("clear".into(),Preset{name:"Clear gift override".into(),tasks:vec![],dispatch_origin:None,
                params:BTreeMap::from([("giftcode".into(),json!({"codes_file":""}))])});Ok(())
        }).unwrap();
        let applied=store.apply_preset(initial.revision.as_deref(),"clear").unwrap();
        let before=fs::read(&store.path).unwrap();
        let portable=migration_transfer::capture(&store,applied.revision.as_deref()).unwrap();
        let payload:Value=serde_json::from_slice(&portable).unwrap();
        assert!(payload.get("dailyPresetUndo").is_none());
        assert!(!String::from_utf8_lossy(&portable).contains("unowned-undo-only.txt"));
        assert_eq!(fs::read(&store.path).unwrap(),before);
        let target=tempfile::tempdir().unwrap();let legacy=target.path().join("legacy");fs::create_dir(&legacy).unwrap();
        let old_sender=serde_json::to_vec(&read_doc(&store)).unwrap();
        let target_path=target.path().join("settings-v1.protected");
        migration_transfer::install(&target_path,&legacy,&old_sender).unwrap();
        let (target_store,installed)=saved(&target_path);
        assert!(installed.daily_preset_undo.is_none());assert_eq!(read_doc(&target_store).params["giftcode"]["codes_file"],"");
        assert!(!legacy.join("unowned-undo-only.txt").exists());
        fs::write(legacy.join("task_params.json"),b"{}").unwrap();
        let imported=store.import_folder(applied.revision.as_deref(),&legacy).unwrap();
        assert!(imported.daily_preset_undo.is_none());
        assert!(store.revert_preset(imported.revision.as_deref()).is_err());
    }
}
