//! Native display facts only; existing signed/update/shutdown tests stay intact.
use super::*;

#[test]
fn large_publisher_revisions_are_not_truncated_by_javascript() {
    let mut release = Release::from(&signed_update(4, 3, 3, false));
    release.policy_revision = 1_795_270_000_000_000_000;
    assert_eq!(serde_json::to_value(release).unwrap()["policyRevision"], "1795270000000000000");
}
fn signed_update(sequence:u64,installed:u64,minimum:u64,rollback:bool)->VerifiedUpdate {
    let key=SigningKey::from_bytes(&[27;32]);
    let sign=|value:&mut Value|{value["signature"]=json!(STANDARD.encode(key.sign(&crate::policy::version::canonical(value).unwrap()).to_bytes()));};
    let mut release=json!({"schema":1,"product":"nvshen-daily","version":"0.3.0","build":"view-fixture","sequence":sequence,"size":100,
        "sha256":"a".repeat(64),"url":"https://github.com/scxshhree/nvshen-daily-releases/releases/download/fixture/app.exe","notes":"release notes","published_at":1,"signature":""});sign(&mut release);
    let mut policy=json!({"schema":1,"product":"nvshen-daily","revision":11,"minimum_sequence":minimum,"allow_rollback":rollback,"release":release,"signature":""});sign(&mut policy);
    let mut artifact=json!({"schema":1,"product":"nvshen-daily","runtime":"tauri-2","platform":"windows","architecture":"x86_64","sequence":sequence,"release_sha256":"a".repeat(64),"signature":""});sign(&mut artifact);
    VerifiedUpdate::fixture_parse(&serde_json::to_vec(&policy).unwrap(),&serde_json::to_vec(&artifact).unwrap(),installed,Architecture::X86_64,&key.verifying_key()).unwrap()
}
#[test]
fn updater_public_policy_view_preserves_signed_optional_required_and_exact_rollback_direction_without_new_authority() {
    for (sequence,installed,minimum,allow,required,back) in [(2,1,1,false,false,false),(2,1,2,false,true,false),(2,1,1,true,true,false),(2,3,1,true,true,true)] {
        let update=signed_update(sequence,installed,minimum,allow);let view=Release::from(&update);let encoded=serde_json::to_value(&view).unwrap();
        assert_eq!(view.required,required);assert_eq!(view.rollback,back);assert_eq!(encoded["minimumSequence"],minimum);assert_eq!(encoded["allowRollback"],allow);assert_eq!(encoded["policyRevision"],11);
        assert_eq!(encoded["sequence"],sequence);assert_eq!(encoded["sha256"],"a".repeat(64));assert_eq!(encoded["architecture"],"x86_64");
        assert!(encoded.get("path").is_none());assert!(encoded.get("ticket").is_none());
    }
}
#[tokio::test]
async fn updater_public_observation_orders_same_generation_progress_finish_cancel_and_shutdown_views() {
    let fake=Fake::new();let controller=Controller::with_driver(fake.clone(),1).unwrap();let idle=controller.snapshot().unwrap();let idle_again=controller.snapshot().unwrap();
    assert!(idle_again.observation>idle.observation);assert_eq!(idle.generation,idle_again.generation);
    let available=controller.check_now().await.unwrap();assert!(available.observation>idle_again.observation);
    let held=fake.stage_gate.clone().acquire_many_owned(100).await.unwrap();let copy=controller.clone();let gen=available.generation;
    let task=tokio::spawn(async move{copy.download(gen,2,&"a".repeat(64)).await});started(&fake.stages).await;
    let first=controller.snapshot().unwrap();let second=controller.snapshot().unwrap();assert_eq!(first.generation,second.generation);assert!(second.observation>first.observation);assert_eq!(second.phase,Phase::Downloading);
    drop(held);let staged=task.await.unwrap().unwrap();assert!(staged.observation>second.observation);assert_eq!(staged.phase,Phase::Staged);
    let observed=controller.snapshot().unwrap();assert!(observed.observation>staged.observation);assert_eq!(observed.generation,staged.generation);
    controller.begin_shutdown().unwrap();let closing=controller.snapshot().unwrap();assert!(closing.observation>observed.observation);assert_eq!(closing.phase,Phase::ShuttingDown);
    assert!(controller.download(closing.generation,2,&"a".repeat(64)).await.is_err());assert_eq!(fake.launches.load(Ordering::SeqCst),0);
}
#[tokio::test]
async fn updater_public_snapshot_serialization_has_exact_camelcase_display_contract_and_observation_exhaustion_fails_closed() {
    let fake=Fake::new();let controller=Controller::with_driver(fake.clone(),1).unwrap();let snapshot=controller.check_now().await.unwrap();let value=serde_json::to_value(&snapshot).unwrap();
    for name in ["observation","generation","phase","busy","cancelRequested","installedSequence","release","downloaded","total","error","nextCheckAt"] {assert!(value.get(name).is_some(),"{name}");}
    assert_eq!(value["phase"],"available");assert!(value["release"]["required"].is_boolean());assert!(value["release"]["rollback"].is_boolean());
    controller.0.state.lock().unwrap().snapshot.observation=u64::MAX;assert!(controller.snapshot().is_err());assert_eq!(fake.launches.load(Ordering::SeqCst),0);assert_eq!(fake.stages.load(Ordering::SeqCst),0);
}
