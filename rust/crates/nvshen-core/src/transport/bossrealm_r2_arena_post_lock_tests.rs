//! New SQL wait after the old Arena exact own/foreign check.
use super::*;
use super::super::bossrealm_native_tests::post_lock_fixture as locked;
fn setup(kind:u16)->std::pin::Pin<Box<dyn std::future::Future<Output=(Fixture,ArenaWorld235)>>>{Box::pin(async move{
    let mut options=options235(if kind==20206{2}else{1});if kind==20207{options["max_buy"]=json!(1);}
    let f=if kind==20207{funded(options).await}else{fixture235(options).await};let mut world=ArenaWorld235::new(1);
    if kind==20207{world.free=0;world.full_absence=true;}if kind==20206{world.refresh_fixture=true;}(f,world)
})}
#[tokio::test]async fn bossrealm_r2_arena_battle_purchase_refresh_late_nonboss_alias_wait_keeps_confirmed_prefix(){
    for kind in[20203,20207,20206]{let(_root,native)=locked::original_native("guildbox_attempts_v1",7).await;let(f,world)=setup(kind).await;
        let armed=locked::arm(if kind==20203{"arena-battle-lease-before-lock"}else{"arena-control-lease-before-lock"},locked::Change::Foreign(native));
        let run=run235(f,world,ArenaFault235::None).await;armed.completed();assert!(!run.trace.commands.contains(&kind));
        if kind==20206{assert_eq!(run.report.as_ref().unwrap().settled,1);assert_eq!(run.trace.draws.len(),1);}
    }
}
#[tokio::test]async fn bossrealm_r2_arena_own_raw_after_old_check_during_new_lock_wait_refuses_battle_and_controls(){
    for kind in[20203,20207,20206]{let(f,world)=setup(kind).await;let armed=locked::arm(if kind==20203{"arena-battle-lease-before-lock"}else{"arena-control-lease-before-lock"},locked::Change::OwnRaw{table:if kind==20203{"arena_attempts235_v1"}else{"arena_controls_v1"},column:"record_json"});
        let run=run235(f,world,ArenaFault235::None).await;armed.completed();assert!(!run.trace.commands.contains(&kind));
    }
}
#[tokio::test]async fn bossrealm_r2_arena_other_role_nonboss_commit_during_new_wait_preserves_real_delivery(){
    for kind in[20203,20207,20206]{let(_root,native)=locked::original_native("guildbox_attempts_v1",8).await;let(f,world)=setup(kind).await;
        let armed=locked::arm(if kind==20203{"arena-battle-lease-before-lock"}else{"arena-control-lease-before-lock"},locked::Change::Foreign(native));
        let run=run235(f,world,ArenaFault235::None).await;armed.completed();assert!(run.trace.commands.contains(&kind));assert!(run.report.as_ref().unwrap().settled>0);
    }
}

// Combined BOSS+Endless table matrix; current native producer unchanged.
#[tokio::test]async fn endless_co_arena_battle_purchase_refresh_late_nonboss_alias_wait_keeps_confirmed_prefix(){
    for kind in[20203,20207,20206]{let(_root,native)=locked::original_endless(7).await;let(f,world)=setup(kind).await;
        let armed=locked::arm(if kind==20203{"arena-battle-lease-before-lock"}else{"arena-control-lease-before-lock"},locked::Change::Foreign(native));
        let run=run235(f,world,ArenaFault235::None).await;armed.completed();assert!(!run.trace.commands.contains(&kind));
        if kind==20206{assert_eq!(run.report.as_ref().unwrap().settled,1);assert_eq!(run.trace.draws.len(),1);}
    }
}
#[tokio::test]async fn endless_co_arena_other_role_nonboss_commit_during_new_wait_preserves_real_delivery(){
    for kind in[20203,20207,20206]{let(_root,native)=locked::original_endless(8).await;let(f,world)=setup(kind).await;
        let armed=locked::arm(if kind==20203{"arena-battle-lease-before-lock"}else{"arena-control-lease-before-lock"},locked::Change::Foreign(native));
        let run=run235(f,world,ArenaFault235::None).await;armed.completed();assert!(run.trace.commands.contains(&kind));assert!(run.report.as_ref().unwrap().settled>0);
    }
}
