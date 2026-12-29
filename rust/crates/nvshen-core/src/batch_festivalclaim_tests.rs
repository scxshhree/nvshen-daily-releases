use super::*;
use serde_json::{json,Value};
use std::path::PathBuf;
struct Fixture{root:tempfile::TempDir,source:PathBuf,store:crate::settings::Store,plan:Option<Request>}
impl Fixture{
    fn new(row:Value,children:Value)->Self{
        let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();
        let mut params=children;params["festivalclaim"]=row;std::fs::write(source.join("task_params.json"),serde_json::to_vec(&params).unwrap()).unwrap();std::fs::write(source.join("unattended.lock"),b"").unwrap();
        let store=crate::settings::Store::new(root.path().join("settings.protected"));let saved=store.import_folder(None,&source).unwrap();let mut plan=request(root.path(),12,Mode::Tasks);plan.keys=vec!["resources".into(),"festivalclaim".into()];
        // Preserve the original twelve logins, but mint their guards from the
        // actual protected AccountStore rather than BatchSelection::fixture.
        let account_store=crate::accounts::Store::new(root.path().join("accounts.protected"));
        let mut accounts=account_store.snapshot().unwrap();
        for(_,login)in plan.accounts.iter(){
            let mut row=crate::accounts::NewAccount::temporary(login.account.to_string(),login.password.to_string(),login.channel);
            row.binding=login.binding.clone();accounts=account_store.add(accounts.revision.as_deref(),row).unwrap();
        }
        let ids=accounts.accounts.iter().map(|row|row.id.clone()).collect::<Vec<_>>();
        plan.accounts=account_store.select_batch(accounts.revision.as_deref(),&ids).unwrap();

        plan.admission=ExecutionAdmission::load(&store,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();Self{root,source,store,plan:Some(plan)}
    }
    fn bytes(&self)->Vec<(PathBuf,Option<Vec<u8>>)> {[self.source.join("task_params.json"),self.root.path().join("settings.protected"),self.source.join("unattended.lock"),self.source.join("unattended.json")].into_iter().map(|path|{let raw=std::fs::read(&path).ok();(path,raw)}).collect()}
    fn unchanged(&self,before:&[(PathBuf,Option<Vec<u8>>)]){for(path,raw)in before{assert_eq!(&std::fs::read(path).ok(),raw);}assert!(!self.root.path().join("free-rewards-v1.sqlite3").exists());assert!(!self.source.join("diamond_spending.sqlite3").exists());}
}
#[test]
fn festivalclaim_normal_twelve_saved_accounts_reach_actual_batch_factory_once(){
    let _catalog=crate::tasks::recruit_entry180_fixture::FestivalclaimEntry::enter();
    for row in [json!({}),json!({"dry_run":true}),json!({"do_festival":false,"do_holiday":false,"do_hook":false}),json!({"do_festival":false,"do_holiday":true,"do_hook":false,"opaque":[]})]{
        let mut fixture=Fixture::new(row,json!({"festival":{"max_claim":0},"actclaim":{"free_pyramid":false},"hangji":{"idle_headroom":0}}));let before=fixture.bytes();
        assert_eq!(fixture.plan.as_ref().unwrap().accounts.len(),12);assert_eq!(fixture.plan.as_ref().unwrap().concurrency,12);fixture.plan.as_ref().unwrap().validate().unwrap();
        let calls=Arc::new(AtomicUsize::new(0));let observed=calls.clone();let controller=Controller::with_factory(Arc::new(move||{observed.fetch_add(1,Ordering::SeqCst);Err("festivalclaim original batch reached factory".into())}));
        assert_eq!(controller.start(fixture.plan.take().unwrap()).unwrap_err(),"festivalclaim original batch reached factory");assert_eq!(calls.load(Ordering::SeqCst),1);fixture.unchanged(&before);
    }
}
#[test]
fn festivalclaim_bad_original_boolean_or_selected_child_fails_before_all_batch_logins(){
    let _catalog=crate::tasks::recruit_entry180_fixture::FestivalclaimEntry::enter();
    for(row,children)in [(json!({"do_holiday":0}),json!({})),(json!({"dry_run":null}),json!({})),(json!({"do_festival":true}),json!({"festival":[1]})),(json!({"do_hook":true}),json!({"hangji":17}))]{
        let mut fixture=Fixture::new(row,children);let before=fixture.bytes();rejected_before_factory(fixture.plan.take().unwrap());fixture.unchanged(&before);
    }
}
#[test]
fn festivalclaim_unselected_bad_child_rows_and_false_stay_exact_in_batch_original(){
    let _catalog=crate::tasks::recruit_entry180_fixture::FestivalclaimEntry::enter();
    let fixture=Fixture::new(json!({"do_festival":false,"do_holiday":false,"do_hook":false,"dry_run":false}),json!({"festival":[],"actclaim":17,"hangji":false}));let before=fixture.bytes();fixture.plan.as_ref().unwrap().validate().unwrap();
    let saved=fixture.store.snapshot().unwrap();let original=crate::settings::festivalclaim::Original::capture(&fixture.store,saved.revision.as_deref(),Some(&fixture.source.canonicalize().unwrap())).unwrap();assert_eq!(original.tasks()["actclaim"],17);assert_eq!(original.tasks()["hangji"],false);fixture.unchanged(&before);
}
