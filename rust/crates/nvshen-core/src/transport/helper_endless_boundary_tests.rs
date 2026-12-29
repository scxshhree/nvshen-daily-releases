//! Same original Endless producer, saved service and TCP peer; no Entry toggle.
use super::*;
use crate::free_rewards::Kind;
use super::super::helper_native_tests::{helper_unknown_donor,copy_real_pending_table};
struct NativeRun {result:Result<crate::free_rewards::ResultSummary,String>,trace:EndlessTrace,root:tempfile::TempDir,path:PathBuf,settings:Store}
#[inline(never)]
fn run(f:Fixture,world:EndlessWorld,fault:EndlessFault)->std::pin::Pin<Box<dyn std::future::Future<Output=NativeRun>>> {Box::pin(run_inner(f,world,fault))}
async fn run_inner(f:Fixture,mut world:EndlessWorld,fault:EndlessFault)->NativeRun {
    let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started}=f;let(service,execution,_http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();
    let work=async{let result=service.helper_endless_original_fixture(execution).await;service.disconnect().await;result};
    let(result,(),trace)=tokio::join!(work,actor.unwrap().run(),endless2_peer(&mut peer,&mut world,fault,native_started));NativeRun{result,trace,root,path:source.join("diamond_spending.sqlite3"),settings}
}
pub(crate) async fn pending_donor(rid:u32)->(tempfile::TempDir,PathBuf) {
    let f=Box::pin(endless2_fixture(endless2_options(),rid,None,NOW)).await;let run=run(f,EndlessWorld::new(rid,crate::endless2::Mode::Daily),EndlessFault::MissingAck).await;
    assert_eq!(run.result.unwrap().kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert_eq!(endless2_rows(&run.path).len(),1);(run.root,run.path)
}
#[tokio::test]
async fn helper_unknown_arriving_at_original_endless_socket_is_rechecked_before_actual_endless_wire() {
    let(_donor,from)=helper_unknown_donor(7).await;let before=fs::read(&from).unwrap();let f=endless2_fixture(endless2_options(),7,None,NOW).await;let target=f.source.join("diamond_spending.sqlite3");let source=from.clone();
    let reached=Arc::new(std::sync::atomic::AtomicBool::new(false));let signal=reached.clone();
    crate::transport::endless2_native::set_test_hook("socket-entering",Box::new(move |_|{signal.store(true,std::sync::atomic::Ordering::SeqCst);copy_real_pending_table(&source,&target,"helper_attempts_v1");}));
    let run=run(f,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;assert!(reached.load(std::sync::atomic::Ordering::SeqCst));let result=run.result.unwrap();assert!(matches!(result.kind,Kind::Pending|Kind::Failed));assert_eq!(result.done,0);assert!(run.trace.writes.is_empty());assert!(run.settings.guildboss_replacement_guard().is_err());assert_eq!(fs::read(from).unwrap(),before);
}
