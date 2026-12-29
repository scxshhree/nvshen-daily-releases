use super::*;
use crate::holy_refine::{public::{Input,SavedOptions},domain::bad};
impl Store{
 pub fn holy_refine_options(&self,expected:Option<&str>)->Result<SavedOptions>{
  let raw=read(&self.path)?;let revision=raw.as_ref().map(|r|digest(r));if revision.as_deref()!=expected{return Err("洗練设置已变化，请重新读取".into());}
  let document=decode(raw.as_deref().map(Vec::as_slice))?;
  let options=document.holy_refine_options.or_else(||document.archive.get("holy_refine_options").cloned()).map(|v|serde_json::from_value(v).map_err(|_|bad())).transpose()?.unwrap_or_default();
  Ok(SavedOptions{revision,options})
 }
 pub fn save_holy_refine_options(&self,expected:Option<&str>,options:Input)->Result<SavedOptions>{
  options.validate()?;let raw=serde_json::to_value(&options).map_err(|_|bad())?;
  let saved=self.update(expected,|document|{document.holy_refine_options=Some(raw);Ok(())})?;
  self.holy_refine_options(saved.revision.as_deref())
 }
 pub(crate) fn holy_refine_custody(&self,expected:Option<&str>)->Result<Option<account_source::Custody>>{
  if expected.is_none(){self.task_admission(None)?;return Ok(None);}
  let value=account_source::Custody::capture(&self.path,MAX_BYTES as u64)?;
  value.require_revision(expected.ok_or("洗練设置尚未保存")?)?;Ok(Some(value))
 }
 pub(crate) fn holy_refine_paths(&self,expected:Option<&str>)->Result<(Snapshot,PathBuf,PathBuf)>{
  let(snapshot,source)=self.task_admission(expected)?;
  let source=source.unwrap_or(self.path.parent().ok_or("洗練数据目录不可用")?.to_path_buf());
  crate::accounts::no_redirect(&source).map_err(|_|"洗練原数据目录无效")?;
  Ok((snapshot,source,self.path.with_file_name("run-history-v1.sqlite3")))
 }
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn holy_refine_options_preserve_explicit_budget_provenance_and_original_archive(){
  let dir=tempfile::tempdir().unwrap();let source=dir.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),b"{}").unwrap();
  let store=Store::new(dir.path().join("settings.protected"));let imported=store.import_folder(None,&source).unwrap();
  let mut care=imported.care;care["spending"]["reserve"]=json!(0);care["spending"]["categories"]["other"]=json!(1000);
  let budget=store.save_care(imported.revision.as_deref(),None,care).unwrap();let original=decode(Some(&read(&store.path).unwrap().unwrap())).unwrap();
  let options=Input{desired:vec![101,104],limit:1,diamonds:200,unlimited:false};let saved=store.save_holy_refine_options(budget.revision.as_deref(),options.clone()).unwrap();
  let after=decode(Some(&read(&store.path).unwrap().unwrap())).unwrap();assert_eq!(after.archive,original.archive);assert_eq!(after.care,original.care);recruit_policy::verify(&after).unwrap();
  assert_eq!(store.holy_refine_options(saved.revision.as_deref()).unwrap().options,options);assert_eq!(store.snapshot().unwrap().revision,saved.revision);
 }
 #[test]
 fn holy_refine_previous_saved_archive_options_remain_readable_and_are_not_rewritten(){
  let dir=tempfile::tempdir().unwrap();let store=Store::new(dir.path().join("settings.protected"));let previous=Input{desired:vec![101],limit:36,diamonds:50,unlimited:false};
  let original=store.update(None,|document|{document.archive.insert("holy_refine_options".into(),serde_json::to_value(&previous).unwrap());document.archive.insert("future_unknown".into(),json!({"false":false,"zero":0,"null":null}));Ok(())}).unwrap();
  assert_eq!(store.holy_refine_options(original.revision.as_deref()).unwrap().options,previous);let before=decode(Some(&read(&store.path).unwrap().unwrap())).unwrap();
  let replacement=Input{desired:vec![104],limit:1,diamonds:0,unlimited:true};let saved=store.save_holy_refine_options(original.revision.as_deref(),replacement.clone()).unwrap();let reopened=Store::new(store.path.clone());
  assert_eq!(reopened.holy_refine_options(saved.revision.as_deref()).unwrap().options,replacement);let after=decode(Some(&read(&store.path).unwrap().unwrap())).unwrap();assert_eq!(after.archive,before.archive);
 }
}
