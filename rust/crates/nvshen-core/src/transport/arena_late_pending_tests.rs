//! Real native pending tables and real Arena transition/socket boundaries.
//! UNAPPLIED/UNCOMPILED/UNRUN. No Record, permission or Step is forged.
use super::*;
#[derive(Clone,Copy)]enum Domain{Pyramid,Box,Story,Gift,Bossrealm}
async fn original_pending(domain:Domain,rid:u32,alias:bool)->(tempfile::TempDir,PathBuf,&'static str){match domain{
    Domain::Bossrealm=>{assert!(alias);let(root,path)=Box::pin(super::bossrealm_native_tests::bossrealm_pending_for_bossrealm(rid)).await;(root,path,"bossrealm_attempts_v1")},
    Domain::Pyramid=>{let(root,path)=Box::pin(super::pyramid_native_tests::pyramid_pending_for_arena(rid,alias)).await;(root,path,"pyramid_attempts_v1")},
    Domain::Box=>{let(root,path)=Box::pin(super::guildbox_native_tests::guildbox_real_pending_for_gift_boundary(rid,alias)).await;(root,path.join("diamond_spending.sqlite3"),"guildbox_attempts_v1")},
    Domain::Story=>{assert_eq!(rid,7);let(root,path)=Box::pin(super::story_sweep_native_tests::native_story_journal_directory(true)).await;(root,path,"story_sweep_attempts_v1")},
    Domain::Gift=>{assert_eq!(rid,7);let root=Box::pin(crate::transport::recruit_native_read::action::usegift_native_journal_fixture(true)).await;let path=root.path().join("legacy/diamond_spending.sqlite3");(root,path,"usegift_attempts_v1")},
}}
fn copy_original_table(from:&Path,to:&Path,table:&str){
    if table!="bossrealm_attempts_v1"{assert!(["pyramid_attempts_v1","guildbox_attempts_v1","story_sweep_attempts_v1","usegift_attempts_v1"].contains(&table));}
    let source=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql:String=source.query_row("SELECT sql FROM sqlite_master WHERE name=?",[table],|row|row.get(0)).unwrap();
    let mut statement=source.prepare(&format!("SELECT id,identity,role_key,record_json FROM {table} ORDER BY rowid")).unwrap();let rows=statement.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(rows.len(),1);let target=Connection::open(to).unwrap();target.execute_batch(&sql).unwrap();for row in rows{target.execute(&format!("INSERT INTO {table} VALUES (?,?,?,?)"),rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
}
async fn funded(options:Value)->Fixture{
    let Fixture{root,source,accounts,settings,authority,actor,peer,..}=fixture235(options).await;drop((authority,actor,peer));let saved=settings.snapshot().unwrap();let mut care=saved.care;care["spending"]["reserve"]=json!(0);care["spending"]["day_limit"]=json!(1000);care["spending"]["categories"]["other"]=json!(20);settings.save_care(saved.revision.as_deref(),None,care).unwrap();Fixture::bind(root,source,accounts,settings,Purpose::Manual).await
}
#[inline(never)]
fn late_case(domain:Domain,point:&'static str,kind:u16,rid:u32,alias:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(async move{
    let(_root,original,table)=original_pending(domain,rid,alias).await;let original_bytes=fs::read(&original).unwrap();let mut options=options235(if kind==20206{2}else{1});if kind==20207{options["max_buy"]=json!(1);}
    let fixture=if kind==20207{funded(options).await}else{fixture235(options).await};let target=fixture.source.join("diamond_spending.sqlite3");let mut world=ArenaWorld235::new(1);if kind==20207{world.free=0;world.full_absence=true;}if kind==20206{world.refresh_fixture=true;}
    let source=fixture.source.clone();let params=fs::read(source.join("task_params.json")).unwrap();let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();let original_for_hook=original.clone();
    crate::transport::arena235::set_late_pending_hook(point,Box::new(move||copy_original_table(&original_for_hook,&target,table)));
    let run=run235(fixture,world,ArenaFault235::None).await;let report=run.report.unwrap();
    if rid==7{assert!(!run.trace.commands.contains(&kind));assert_eq!(run.trace.draws.len(),usize::from(kind==20206));assert_eq!(report.settled,usize::from(kind==20206)as u32);if kind==20206{let rows=states235(&source.join("diamond_spending.sqlite3"));assert!(rows.iter().any(|(_,raw)|serde_json::from_str::<Value>(raw).unwrap()["state"]=="complete"));}}
    else{assert!(run.trace.commands.contains(&kind));assert!(report.settled>0);assert!(!report.pending);}
    if rid==7&&kind==20203&&point=="battle-wire-sql" {
        let rows=states235(&source.join("diamond_spending.sqlite3"));
        assert_eq!(rows.len(),1);
        assert_eq!(serde_json::from_str::<Value>(&rows[0].1).unwrap()["state"],"not_sent");
    }
    assert_eq!(fs::read(original).unwrap(),original_bytes);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);
})}
#[tokio::test]async fn arena_late_pyramid_alias_at_each_battle_handed_wire_socket_blocks_before20203(){for point in["battle-handed-sql","battle-wire-sql","battle-socket-entering"]{late_case(Domain::Pyramid,point,20203,7,true).await;}}
#[tokio::test]async fn arena_late_box_alias_at_each_battle_handed_wire_socket_blocks_before20203(){for point in["battle-handed-sql","battle-wire-sql","battle-socket-entering"]{late_case(Domain::Box,point,20203,7,true).await;}}
#[tokio::test]async fn arena_late_story_gift_at_each_battle_handed_wire_socket_blocks_before20203(){for domain in[Domain::Story,Domain::Gift]{for point in["battle-handed-sql","battle-wire-sql","battle-socket-entering"]{late_case(domain,point,20203,7,false).await;}}}
#[tokio::test]async fn arena_late_pyramid_box_alias_at_each_control_handed_wire_socket_blocks_before20207(){for domain in[Domain::Pyramid,Domain::Box]{for point in["control-handed-sql","control-wire-sql","control-socket-entering"]{late_case(domain,point,20207,7,true).await;}}}
#[tokio::test]async fn arena_late_story_gift_at_control_handed_wire_socket_blocks_before20207(){for domain in[Domain::Story,Domain::Gift]{for point in["control-handed-sql","control-wire-sql","control-socket-entering"]{late_case(domain,point,20207,7,false).await;}}}
#[tokio::test]async fn arena_late_pyramid_box_alias_refresh_keeps_confirmed_battle_prefix_without20206(){for domain in[Domain::Pyramid,Domain::Box]{for point in["control-handed-sql","control-wire-sql","control-socket-entering"]{late_case(domain,point,20206,7,true).await;}}}
#[tokio::test]async fn arena_late_other_role_pyramid_box_does_not_block_original_battle_and_purchase(){for domain in[Domain::Pyramid,Domain::Box]{for kind in[20203,20207]{let point=if kind==20203{"battle-socket-entering"}else{"control-socket-entering"};late_case(domain,point,kind,9,true).await;}}}

#[tokio::test]async fn arena_bossrealm_combination_same_role_alias_blocks_each_real_battle_handed_wire_socket(){for point in["battle-handed-sql","battle-wire-sql","battle-socket-entering"]{late_case(Domain::Bossrealm,point,20203,7,true).await;}}
#[tokio::test]async fn arena_bossrealm_combination_same_role_alias_blocks_real_purchase_and_refresh_after_confirmed_prefix(){for kind in[20207,20206]{for point in["control-handed-sql","control-wire-sql","control-socket-entering"]{late_case(Domain::Bossrealm,point,kind,7,true).await;}}}
#[tokio::test]async fn arena_bossrealm_combination_other_role_unknown_keeps_original_native_battle_and_purchase(){for kind in[20203,20207]{late_case(Domain::Bossrealm,if kind==20203{"battle-socket-entering"}else{"control-socket-entering"},kind,9,true).await;}}

#[path="bossrealm_r2_arena_post_lock_tests.rs"]mod bossrealm_r2_post_lock;

#[path="endless2_r2_arena_post_lock_tests.rs"]mod endless2_r2_post_lock;
