//! Real original public Context, unknown wire row, migrated directory and aliases.
use super::*;
use std::fs;
#[tokio::test]
async fn migrated_real_tutorial_unknown_blocks_new_alias_next_day_and_keeps_other_role_independent(){
    let options=tutorial_options(tutorial::Task::Trial);
    let original=tutorial_run(TutorialWorld::new(tutorial::Task::Trial),TutorialFault::MissingAck,None,options.clone()).await;
    let rows=tutorial_rows(&original.path);assert_eq!(tutorial_states(&rows),vec!["wire_entered"]);
    let destination=tempfile::tempdir().unwrap();let legacy=destination.path().join("legacy");fs::create_dir(&legacy).unwrap();
    for name in ["task_params.json","all_roles.json","unattended.lock","diamond_spending.sqlite3"]{fs::copy(original.source.join(name),legacy.join(name)).unwrap();}
    let free=destination.path().join("free-rewards-v1.sqlite3");if original.free.exists(){fs::copy(&original.free,&free).unwrap();}
    let mut capture=crate::migration_lineage::Capture::new();
    crate::migration_lineage::capture_databases(original.free.parent().unwrap(),Some(&original.source),&mut capture).unwrap();
    let portable=capture.finish().unwrap();crate::migration_lineage::install(destination.path(),&legacy,&portable,None).unwrap();
    crate::migration_lineage::verify_databases(destination.path(),Some(&legacy)).unwrap();
    let migrated=legacy.join("diamond_spending.sqlite3");assert_eq!(tutorial_rows(&migrated),rows);
    crate::economic::assert_combination_pending_original(&migrated,7,"ns_300",true);crate::economic::assert_combination_pending_original(&migrated,9,"ns_300",false);
    for now in [NOW,NOW+86400]{let mut world=TutorialWorld::new(tutorial::Task::Trial);world.now=now;let again=tutorial_run(world,TutorialFault::None,Some((legacy.clone(),free.clone())),options.clone()).await;assert!(again.trace.writes.is_empty());assert_eq!(tutorial_rows(&migrated),rows);}
    let mut other=TutorialWorld::new(tutorial::Task::Trial);other.rid=9;let result=tutorial_run(other,TutorialFault::None,Some((legacy.clone(),free)),options).await;assert_eq!(result.result.as_ref().unwrap().kind,Kind::Completed,"{}",result.result.as_ref().unwrap().detail);assert_eq!(tutorial_rows(&migrated)[0],rows[0]);assert_eq!(tutorial_rows(&original.path),rows);
}
