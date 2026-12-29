//! Boss-only original continuous authority; these fixtures grant no sender.
use super::*;
use crate::codec;
const NOW:i64=1_793_621_877;
struct World{codec:Codec,role:Packet,scope:RunScope,clock:NativeClock,held:BossrealmClockScope}
impl World{
 fn new(time:i64)->Self{let codec=Codec::new(crate::PROTOCOL).unwrap();let role=Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:120};let data:Value=codec.schema.recv["10301"].iter().map(|f|{let v=match f.name.as_str(){"rid"=>json!(7),"srv_id"=>json!("ns_300"),"name"=>json!("Fixture"),_ if f.kind=="array"=>json!([]),_ if f.kind=="string"=>json!(""),_=>json!(0)};(f.name.clone(),v)}).collect();let packet=Packet{sequence:1,command:10301,body:codec::encode_fields(&codec.schema.recv["10301"],&data,0).unwrap().into(),data:Some(data),tail:vec![].into()};let nonce=SessionNonce::generate();let clock=NativeClock{sequence:2,time:Some(time),at:Instant::now()};let observed=clock.observation(nonce).unwrap();let scope=RunScope::anchor_native(&role,time,&observed,time).unwrap();let held=BossrealmClockScope::from_original(&scope,&observed,&Constraints::role_day()).unwrap();Self{codec,role:packet,scope,clock,held}}
 fn control(&mut self)->Result<(BossrealmControlGuard,NativeTime),Cause>{self.held.check_control_actor(&self.codec,self.scope.nonce,Some(&self.role),Some(&self.clock),0)}
 fn result(&mut self)->Result<(BossrealmResultGuard,NativeTime),Cause>{self.held.check_result_actor(&self.codec,self.scope.nonce,Some(&self.role),Some(&self.clock),0)}
}
#[tokio::test(start_paused=true)]async fn bossrealm_r3_continuous_clock_keeps_original_highwater_and_day_beyond_first_180(){let mut w=World::new(NOW);let nonce=w.scope.nonce;let started=w.scope.started;let day=w.scope.day;let deadline=w.held.deadline().unwrap();for tick in 1..=34{tokio::time::advance(Duration::from_secs(6)).await;w.clock=NativeClock{sequence:2+tick,time:Some(NOW+(tick*6)as i64),at:Instant::now()};w.control().unwrap();assert_eq!(w.scope.nonce,nonce);assert_eq!(w.scope.started,started);assert_eq!(w.scope.day,day);assert_eq!(w.held.deadline().unwrap(),deadline);assert!(Arc::ptr_eq(&w.scope.high_water,&w.held.scope.high_water));}assert!(w.held.clock.time>=NOW+204);assert_eq!(w.held.scope.started,NOW);}
#[tokio::test(start_paused=true)]async fn bossrealm_r3_original_outer_deadline_and_expiry_can_only_tighten(){let mut w=World::new(NOW);let original=w.held.deadline().unwrap();let mut shared=w.held.constraints.clone();shared.bound_deadline(Instant::now()+Duration::from_secs(5));assert!(w.held.deadline().unwrap()<original);shared.bound_absolute_expiry((NOW+3)as u32).unwrap();tokio::time::advance(Duration::from_secs(3)).await;assert_eq!(w.result().err(),Some(Cause::ScopeChanged));assert_eq!(w.held.clock_query_precheck(&w.codec,w.scope.nonce,Some(&w.role)),Err(Cause::ScopeChanged));}
#[tokio::test(start_paused=true)]async fn bossrealm_r3_9_second_control_10_second_result_and_original_midnight_remain_strict(){let mut w=World::new(NOW);tokio::time::advance(Duration::from_secs(9)).await;assert_eq!(w.control().err(),Some(Cause::ScopeChanged));w.result().unwrap();tokio::time::advance(Duration::from_secs(1)).await;assert_eq!(w.result().err(),Some(Cause::ScopeChanged));let midnight=(crate::spending::server_day(NOW).unwrap()+1)*86400-28800;let mut w=World::new(midnight-2);tokio::time::advance(Duration::from_secs(2)).await;w.clock=NativeClock{sequence:3,time:Some(midnight),at:Instant::now()};assert_eq!(w.control().err(),Some(Cause::ScopeChanged));assert_eq!(w.result().err(),Some(Cause::ScopeChanged));}
#[tokio::test(start_paused=true)]async fn bossrealm_r3_new_clock_never_changes_other_modules_or_accepts_foreign_nonce_role_and_epoch(){let mut w=World::new(NOW);assert!(include_str!("stonedun_clock_scope.rs").contains("!(1..=180).contains(&wait_seconds)"));assert_eq!(w.held.clock_query_precheck(&w.codec,SessionNonce::generate(),Some(&w.role)),Err(Cause::ScopeChanged));let mut changed=w.role.clone();changed.sequence=0;assert_eq!(w.held.clock_query_precheck(&w.codec,w.scope.nonce,Some(&changed)),Err(Cause::ScopeChanged));w.held.constraints.pin_catalog(0).unwrap();assert_eq!(w.held.check_control_actor(&w.codec,w.scope.nonce,Some(&w.role),Some(&w.clock),1).err(),Some(Cause::ScopeChanged));let(result,_)=w.result().unwrap();assert_eq!(result.account_send_permit().err(),Some(Cause::ScopeChanged));}

#[tokio::test(start_paused=true)]
async fn bossrealm_current_refresh_signing_keeps_original_day_deadline_and_cannot_refresh_mutation_authority(){
    let mut w=World::new(NOW);let original=w.held.deadline().unwrap();let highwater=w.scope.high_water.clone();
    tokio::time::advance(Duration::from_secs(11)).await;
    assert_eq!(w.held.refresh_signing_time(&w.codec,w.scope.nonce,Some(&w.role)).unwrap(),NOW+11);
    assert_eq!(w.control().err(),Some(Cause::ScopeChanged));assert_eq!(w.result().err(),Some(Cause::ScopeChanged));
    assert_eq!(w.held.deadline().unwrap(),original);assert!(Arc::ptr_eq(&highwater,&w.held.scope.high_water));
    assert_eq!(w.held.refresh_signing_time(&w.codec,SessionNonce::generate(),Some(&w.role)),Err(Cause::ScopeChanged));
    w.clock=NativeClock{sequence:3,time:Some(NOW+11),at:Instant::now()};w.control().unwrap();
    assert_eq!(w.held.refresh_signing_time(&w.codec,w.scope.nonce,Some(&w.role)).unwrap(),NOW+11);
    let mut bounds=w.held.constraints.clone();bounds.bound_deadline(Instant::now()+Duration::from_secs(1));
    tokio::time::advance(Duration::from_secs(1)).await;
    assert_eq!(w.held.refresh_signing_time(&w.codec,w.scope.nonce,Some(&w.role)),Err(Cause::ScopeChanged));
}
