//! Real pending producers remain byte-for-byte intact during readonly preview.
use super::*;
use super::super::festivalclaim_native_tests::blackshop_bridge as free;
fn files(path:&Path)->Vec<(PathBuf,Vec<u8>)>{
    fn walk(root:&Path,path:&Path,out:&mut Vec<(PathBuf,Vec<u8>)>){
        if !path.exists(){return;}for entry in fs::read_dir(path).unwrap(){let entry=entry.unwrap();let p=entry.path();let kind=entry.file_type().unwrap();assert!(!kind.is_symlink());if kind.is_dir(){walk(root,&p,out);}else{assert!(kind.is_file());out.push((p.strip_prefix(root).unwrap().into(),fs::read(p).unwrap()));}}
    }let mut result=Vec::new();walk(path,path,&mut result);result.sort_by(|a,b|a.0.cmp(&b.0));result
}
fn copy_receipts(from:&Path,to:&Path){for(relative,raw)in files(from){let target=to.join(relative);fs::create_dir_all(target.parent().unwrap()).unwrap();fs::write(target,raw).unwrap();}}
fn preview_options()->Value{let mut value=cart();value["dry_run"]=json!(true);value}
fn absent_or_bytes(path:&Path)->Option<Vec<u8>>{if path.exists(){Some(fs::read(path).unwrap())}else{None}}
async fn preview(fixture:Fixture)->ShopRun{
    let source_before=files(&fixture.source);let free=fixture.root.path().join("free-rewards-v1.sqlite3");let free_before=absent_or_bytes(&free);
    let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;let result=run.result.as_ref().unwrap();assert_eq!(result.kind,Kind::Skipped,"{result:#?}");assert_eq!(result.done,0);
    assert_eq!(run.trace.commands.iter().filter(|&&command|command==13403).count(),1);assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.iter().any(|command|matches!(*command,13405|13407)));
    assert_eq!(files(&run.source),source_before,"preview must not create/change any economic ledger, Python receipt, history or lock");assert_eq!(absent_or_bytes(&free),free_before);run
}
#[tokio::test]
async fn blackshop_r3_readonly_preview_with_real_same_role_native_unknown_reads_shelf_without_any_new_record(){
    let donor=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::MissingAck).await;assert_eq!(donor.result.as_ref().unwrap().kind,Kind::Pending);assert_eq!(donor.trace.writes.len(),1);
    let original=files(&donor.source);let path=donor.source.join("diamond_spending.sqlite3");let rows=shop_rows(&path);assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    let fixture=shop_fixture(preview_options(),0).await;fs::copy(&path,fixture.source.join("diamond_spending.sqlite3")).unwrap();copy_receipts(&donor.source.join("blackshop_receipts"),&fixture.source.join("blackshop_receipts"));
    let run=preview(fixture).await;assert_eq!(shop_rows(&run.source.join("diamond_spending.sqlite3")),rows);assert_eq!(files(&donor.source),original);
}
#[tokio::test]
async fn blackshop_r3_readonly_preview_with_real_same_role_composite_unknown_reads_shelf_without_mutation_journal(){
    let(_donor,path)=free::pending_donor(7).await;let original=fs::read(&path).unwrap();let input=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let before:String=input.query_row("SELECT before_json FROM free_reward_receipts WHERE state='attempted'",[],|r|r.get(0)).unwrap();let value:Value=serde_json::from_str(&before).unwrap();assert!(value.get(crate::receipts::ordinary::ORIGIN_KEY).is_some());drop(input);
    let fixture=shop_fixture(preview_options(),0).await;fs::copy(&path,fixture.root.path().join("free-rewards-v1.sqlite3")).unwrap();assert!(!fixture.source.join("diamond_spending.sqlite3").exists());
    let run=preview(fixture).await;assert!(!run.source.join("diamond_spending.sqlite3").exists());assert!(!run.source.join("blackshop_receipts").exists());assert_eq!(fs::read(&path).unwrap(),original);
}
