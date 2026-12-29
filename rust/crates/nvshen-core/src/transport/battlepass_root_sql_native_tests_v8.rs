//! Real original native pending rows injected only at the final socket boundary.
use super::*;
use crate::economic::battlepass::review_v8;
pub(super) struct Seed { _root:tempfile::TempDir, path:PathBuf }
#[tokio::test]async fn battlepass_v8_root_final_socket_sees_late_original_gate_pending_and_keeps_claim_unsent(){pass_case(PassCase::SocketLateGate).await;}
#[tokio::test]async fn battlepass_v8_root_final_socket_same_role_alias_box_pending_keeps_original_pass_pending(){pass_case(PassCase::SocketLateBox).await;}
#[tokio::test]async fn battlepass_v8_root_final_socket_other_role_alias_box_does_not_block_real_claim(){pass_case(PassCase::SocketOtherRoleBox).await;}
#[tokio::test]async fn battlepass_v8_root_final_socket_replays_own_durable_progress_bytes_before_claim(){pass_case(PassCase::SocketOwnTamper).await;}
#[inline(never)]
pub(super) fn seed(case:PassCase)->std::pin::Pin<Box<dyn std::future::Future<Output=Option<Seed>>>>{Box::pin(seed_inner(case))}
async fn seed_inner(case:PassCase)->Option<Seed>{
    if matches!(case,PassCase::SocketLateGuildsecret|PassCase::SocketOtherRoleGuildsecret){let rid=if matches!(case,PassCase::SocketOtherRoleGuildsecret){9}else{7};let(root,path)=super::super::super::super::guildsecret_native_tests::current_combination::pending_donor(rid).await;return Some(Seed{_root:root,path});}

    if matches!(case,PassCase::SocketLateEndless|PassCase::SocketOtherRoleEndless){
        let rid=if matches!(case,PassCase::SocketOtherRoleEndless){9}else{7};
        let(root,path)=super::super::super::super::endless2_native_tests::current_combination::pending_donor(rid).await;
        return Some(Seed{_root:root,path});
    }

    if matches!(case,PassCase::SocketLateBoss|PassCase::SocketOtherRoleBoss){
        let rid=if matches!(case,PassCase::SocketOtherRoleBoss){9}else{7};
        let(root,path)=Box::pin(super::super::super::super::bossrealm_native_tests::current_combination::pending_donor(rid)).await;
        return Some(Seed{_root:root,path});
    }

    if !matches!(case,PassCase::SocketLateBox|PassCase::SocketLateBoss|PassCase::SocketOtherRoleBox|PassCase::SocketOtherRoleBoss){return None;}
    let rid=if matches!(case,PassCase::SocketOtherRoleBox|PassCase::SocketOtherRoleBoss){9}else{7};
    let(root,source)=Box::pin(super::super::super::super::guildbox_native_tests::guildbox_real_pending_for_gift_boundary(rid,true)).await;
    Some(Seed{_root:root,path:source.join("diamond_spending.sqlite3")})
}
pub(super) fn arm(case:PassCase,source:&Path,seed:Option<Seed>){
    if !matches!(case,PassCase::SocketLateGate|PassCase::SocketLateBox|PassCase::SocketLateBoss|PassCase::SocketLateEndless|PassCase::SocketOtherRoleBox|PassCase::SocketOtherRoleBoss|PassCase::SocketOtherRoleEndless|PassCase::SocketLateGuildsecret|PassCase::SocketOtherRoleGuildsecret|PassCase::SocketOwnTamper){assert!(seed.is_none());return;}
    let target=source.join("diamond_spending.sqlite3");
    let gate_values=if matches!(case,PassCase::SocketLateGate){
        let mut policy=crate::spending::Policy::default();policy.reserve=0;policy.categories.insert("other".into(),100);
        let base=crate::spending::Gate::new(&target,"recruit71","gjx",7,"ns_300",policy.clone()).unwrap();base.begin("other",1,10000,i64::from(NOW),crate::spending::Options::default()).unwrap().cancel_unsent().unwrap();
        let root=tempfile::tempdir().unwrap();let path=root.path().join("original.sqlite3");let gate=crate::spending::Gate::new(&path,"recruit71","gjx",7,"ns_300",policy).unwrap();
        let mut debit=gate.begin("other",1,10000,i64::from(NOW),crate::spending::Options::default()).unwrap();debit.mark_sent(i64::from(NOW)).unwrap();drop(debit);
        let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let values=db.query_row("SELECT * FROM entries WHERE state='pending'",[],|row|(0..10).map(|i|row.get::<_,rusqlite::types::Value>(i)).collect::<rusqlite::Result<Vec<_>>>()).unwrap();Some(values)
    }else{None};
    crate::transport::battlepass_executor::tests::review_v8_after_handoff(Box::new(move|_|{
        review_v8::arm("socket",Box::new(move||{
            if let Some(values)=gate_values{let db=Connection::open(&target).unwrap();db.execute("INSERT INTO entries VALUES (?,?,?,?,?,?,?,?,?,?)",rusqlite::params_from_iter(values.iter())).unwrap();}
            else if let Some(seed)=seed{
                if matches!(case,PassCase::SocketLateGuildsecret|PassCase::SocketOtherRoleGuildsecret){super::super::super::super::guildsecret_native_tests::current_combination::copy_native(&seed.path,&target);return;}

                if matches!(case,PassCase::SocketLateEndless|PassCase::SocketOtherRoleEndless){
                    super::super::super::super::endless2_native_tests::current_combination::copy_native(&seed.path,&target,"endless2_attempts_v1");return;
                }

                if matches!(case,PassCase::SocketLateBoss|PassCase::SocketOtherRoleBoss){super::super::super::super::bossrealm_native_tests::copy_bossrealm_combination_table(&seed.path,&target,"bossrealm_attempts_v1");}
                else{copy_box(&seed.path,&target);}
            }
            else{let db=Connection::open(&target).unwrap();let raw:String=db.query_row("SELECT progress_json FROM battlepass_runs",[],|r|r.get(0)).unwrap();let mut value:Value=serde_json::from_str(&raw).unwrap();value["root_tamper"]=json!(true);assert_eq!(db.execute("UPDATE battlepass_runs SET progress_json=?",[serde_json::to_string(&value).unwrap()]).unwrap(),1);}
        }));
    }));
}
fn copy_box(from:&Path,to:&Path){
    let source=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql:String=source.query_row("SELECT sql FROM sqlite_master WHERE name='guildbox_attempts_v1'",[],|r|r.get(0)).unwrap();
    let mut query=source.prepare("SELECT id,identity,role_key,record_json FROM guildbox_attempts_v1 ORDER BY rowid").unwrap();let rows=query.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert_eq!(rows.len(),1);
    let target=Connection::open(to).unwrap();target.execute_batch(&sql).unwrap();for row in rows{target.execute("INSERT INTO guildbox_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
}
pub(super) fn assert_pending(case:PassCase,path:&Path){
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    if matches!(case,PassCase::SocketLateGuildsecret|PassCase::SocketOtherRoleGuildsecret){let rows:u32=db.query_row("SELECT COUNT(*) FROM guildsecret_attempts_v1",[],|r|r.get(0)).unwrap();assert_eq!(rows,1);let raw:String=db.query_row("SELECT record_json FROM guildsecret_attempts_v1",[],|r|r.get(0)).unwrap();assert_eq!(serde_json::from_str::<Value>(&raw).unwrap()["state"],"wire_entered");return;}

    if matches!(case,PassCase::SocketLateEndless|PassCase::SocketOtherRoleEndless){assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM endless2_attempts_v1",[],|r|r.get(0)).unwrap(),1);return;}

    if matches!(case,PassCase::SocketLateBoss|PassCase::SocketOtherRoleBoss){assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM bossrealm_attempts_v1",[],|r|r.get(0)).unwrap(),1);return;}

    if matches!(case,PassCase::SocketLateGate){assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries WHERE state='pending'",[],|r|r.get(0)).unwrap(),1);}
    else if matches!(case,PassCase::SocketLateBox|PassCase::SocketLateBoss|PassCase::SocketOtherRoleBox|PassCase::SocketOtherRoleBoss){assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM guildbox_attempts_v1",[],|r|r.get(0)).unwrap(),1);}
    else{let raw:String=db.query_row("SELECT progress_json FROM battlepass_runs",[],|r|r.get(0)).unwrap();assert_eq!(serde_json::from_str::<Value>(&raw).unwrap()["root_tamper"],true);}
}

#[tokio::test]async fn battlepass_bossrealm_combination_late_same_role_alias_unknown_blocks_final_native_socket_and_keeps_original_pass_pending(){pass_case(PassCase::SocketLateBoss).await;}
#[tokio::test]async fn battlepass_bossrealm_combination_other_role_unknown_preserves_original_final_native_delivery(){pass_case(PassCase::SocketOtherRoleBoss).await;}

#[tokio::test]
async fn endless_co_actual_v8_late_saved_alias_unknown_blocks_original_single_pass_socket(){pass_case(PassCase::SocketLateEndless).await;}
#[tokio::test]
async fn endless_co_actual_v8_other_role_unknown_keeps_original_single_pass_socket_usable(){pass_case(PassCase::SocketOtherRoleEndless).await;}

#[tokio::test]async fn guildsecret_actual_unknown_same_role_alias_blocks_original_v8_pass_final_socket(){pass_case(PassCase::SocketLateGuildsecret).await;}
#[tokio::test]async fn guildsecret_actual_unknown_other_role_keeps_original_v8_pass_final_socket_and_private_facts(){pass_case(PassCase::SocketOtherRoleGuildsecret).await;}
