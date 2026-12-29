//! B performs actual native DAILY settlement while A's prior retry remains untouched.
use super::*;

fn daily_fields210(value:&Value)->Value {
    Value::Object(value.as_object().unwrap().iter().filter(|(key,_)|key.starts_with("daily_"))
        .map(|(key,value)|(key.clone(),value.clone())).collect())
}

#[inline(never)]
fn fixture210() -> std::pin::Pin<Box<dyn std::future::Future<Output = Fixture>>> {
    Box::pin(fixture210_inner())
}

async fn fixture210_inner()->Fixture {
    let first=fixture190(json!({"high_times":1,"normal_times":0,"friend_times":0})).await;
    let Fixture {root,source,accounts,settings,authority,actor,peer,..}=first;
    drop((authority,actor,peer));
    let saved=settings.snapshot().unwrap();let mut care=saved.care;
    care["dispatch"]["enabled"]=json!(true);care["dispatch"]["idle_enabled"]=json!(false);
    care["dispatch"]["diamond_refresh"]=json!(false);care["dispatch"]["max_orders"]=json!(1);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    let store=AccountStore::new(accounts.clone());let current=store.snapshot().unwrap();
    let mut previous=NewAccount::temporary("prior-daily210-a".into(),"synthetic-a-password".into(),Channel::Gjx);
    previous.binding=Some(Binding {rid:8,server_id:"ns_301".into(),name:"Prior A".into()});
    store.add(current.revision.as_deref(),previous).unwrap();
    Box::pin(Fixture::bind(root,source,accounts,settings,Purpose::Daily)).await
}

#[tokio::test]
async fn recruit210_actual_mixed_global_accounts_reserve_only_b_and_preserve_a_retry_through_native_settlement() {
    mixed_daily_settlement().await;
}

#[inline(never)]
fn mixed_daily_settlement() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(mixed_daily_settlement_inner())
}

async fn mixed_daily_settlement_inner() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture210().await;let journal=fixture.journal();
    let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=fixture;
    let (service,admission,http)=authority.recruit180_into_service();
    let account_store=AccountStore::new(accounts);let all=account_store.snapshot().unwrap();
    let a=all.accounts.iter().find(|row|row.account=="prior-daily210-a").unwrap();
    let b=all.accounts.iter().find(|row|row.account=="recruit71").unwrap();
    let a_identity=crate::spending::identity(&a.account,a.channel.id(),8,"ns_301").unwrap();
    let b_identity=crate::spending::identity(&b.account,b.channel.id(),7,"ns_300").unwrap();
    let day=chrono::DateTime::from_timestamp(i64::from(NOW),0).unwrap()
        .with_timezone(&chrono::FixedOffset::east_opt(8*3600).unwrap()).format("%Y-%m-%d").to_string();
    let a_row=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,"daily_retry":["sign"],
        "daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{},"maintenance_state":"done","next_at":NOW-1});
    let original_a=daily_fields210(&a_row);let mut ledger=json!({"schema":1,"enabled":true,"roles":{}});
    ledger["roles"][&a_identity]=a_row;
    // This is a new temporary legacy fixture baseline, not a result or mutation
    // authority. B's completion below must come from the real queued native flow.
    let runtime_path=root.path().join("caretaker.protected");
    fs::write(&runtime_path,crate::credentials::protect(&serde_json::to_vec(&json!({
        "schema":1,"state":ledger,"pending":null
    })).unwrap()).unwrap()).unwrap();
    let runtime=RuntimeStore::new(runtime_path).unwrap();let initial=runtime.snapshot().unwrap();
    let saved=settings.snapshot().unwrap();
    assert_eq!(initial.plan(&all.accounts,&saved.care,i64::from(NOW)).unwrap().unwrap().account_ids().len(),2);
    let plan=initial.plan_native202(&all.accounts,&saved.care,i64::from(NOW)).unwrap().unwrap();
    assert_eq!(plan.kind(),"daily");assert_eq!(plan.account_ids(),vec![b.id.clone()]);
    let selection=account_store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();
    let reserved=runtime.reserve_selected(initial.revision.as_deref(),&plan,&selection).unwrap();
    let bound=runtime.bind_daily190(&reserved,&plan,&admission,&selection).unwrap();
    let guard=selection.guard_for(&b.id).unwrap().unwrap();
    let role=crate::login::gateway::Role {rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let owner=bound.select(guard,"recruit71","gjx",&role).unwrap();
    let after_reserve=runtime.snapshot().unwrap();
    assert_eq!(daily_fields210(&after_reserve.ledger.value()["roles"][&a_identity]),original_a);
    assert_eq!(after_reserve.ledger.value()["roles"][&b_identity]["daily_state"],"reserved");
    let (_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
    let mut peer=peer.unwrap();let mut world=World180::new(1,2,2);let cancel=CancellationToken::new();
    let queued=async {
        let facts=service.run_daily_recruit190(7,admission.clone(),owner.clone()).await.unwrap();
        assert!(facts.completed()&&facts.daily_quest_complete());owner.report(&facts).unwrap();
        service.disconnect().await;facts
    };
    let server=Box::pin(serve180(&mut peer,&mut world,Fault180::None,&cancel,native_started,&source,&settings,&journal));
    let (facts,(),trace)=tokio::join!(Box::pin(queued),actor.unwrap().run(),server);
    assert_eq!(facts.evidence()["confirmedPrefix"],1);
    let settled=bound.settle(&reserved).unwrap();assert!(settled.pending_id.is_none());
    assert_eq!(daily_fields210(&settled.ledger.value()["roles"][&a_identity]),original_a);
    assert!(!settled.ledger.value()["roles"][&b_identity]["daily_retry"].as_array().unwrap().iter().any(|key|key=="recruit"));
    let at=facts.recorded_at190().unwrap();
    let next=settled.plan_native202(&all.accounts,&saved.care,at).unwrap().unwrap();
    assert_eq!(next.kind(),"maintenance");assert!(next.account_ids().contains(&a.id));
    let maintenance_accounts=account_store.select_batch(all.revision.as_deref(),&next.account_ids()).unwrap();
    let maintenance=runtime.reserve_selected(settled.revision.as_deref(),&next,&maintenance_accounts).unwrap();
    runtime.bind_maintenance(&maintenance,&next,admission.settings_revision().unwrap()).unwrap();
    let next_state=runtime.snapshot().unwrap();
    assert_eq!(daily_fields210(&next_state.ledger.value()["roles"][&a_identity]),original_a);
    assert_eq!(next_state.ledger.value()["roles"][&a_identity]["maintenance_state"],"reserved");
    assert_eq!(trace.iter().filter(|request|request.command==23201).count(),1);
    assert_eq!(draw_rows(&journal).len(),1);
    let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),2);
}
