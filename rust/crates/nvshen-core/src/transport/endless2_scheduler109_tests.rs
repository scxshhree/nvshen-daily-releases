use super::*;

#[tokio::test]
async fn endless2_scheduler109_full_and_resume_sources_run_daily_without_rewriting_settings() {
    let _entry=crate::tasks::recruit_entry180_fixture::EndlessEntry::enter();
    for resume in [false,true] {
        let mut options=full_options();
        options["resume_only"]=json!(resume);
        options["future"]=json!({"original":[0,false,null],"enabled":false});
        let Fixture{root,source,accounts,settings:_,authority,actor,peer,native_started}=
            endless2_fixture(options.clone(),7,None,NOW).await;
        let params=fs::read(source.join("task_params.json")).unwrap();
        let protected=fs::read(root.path().join("settings.protected")).unwrap();
        let account_bytes=fs::read(&accounts).unwrap();
        let account_store=AccountStore::new(accounts.clone());
        let saved=account_store.snapshot().unwrap();
        let account=&saved.accounts[0];
        let role=account.primary_role.as_ref().unwrap();
        let scheduler=crate::scheduler::Store::new(root.path().join("scheduler-v1.json"));
        let ts=i64::from(NOW);
        let plan=scheduler.save(None,crate::scheduler::Edit{
            id:None,name:"Scheduled endless".into(),enabled:true,mode:"interval".into(),time:"08:00".into(),
            interval_min:1,days:vec![0,1,2,3,4,5,6],tasks:vec!["endless2".into()],
            account_ids:vec![account.id.clone()],timezone_offset_seconds:28800,catch_up:true,
        },ts).unwrap();
        let reservation=scheduler.reserve(plan.revision.as_deref(),&plan.rows[0].id,vec![
            crate::scheduler::Target{account_id:account.id.clone(),rid:role.rid,server_id:role.server_id.clone()}
        ],ts,false).unwrap();
        let (service,execution,_http)=authority.arena315_into_service().await;
        let work=async{
            let batch=service.run_admitted_tasks(vec!["endless2".into()],7,role.rid,role.server_id.clone(),
                execution.for_scheduler(&reservation)).await;
            service.disconnect().await;
            batch
        };
        let socket=tokio::spawn(actor.unwrap().run());
        let mut peer=peer.unwrap();
        let mut world=EndlessWorld::new(role.rid,crate::endless2::Mode::Daily);
        let (batch,trace)=tokio::join!(Box::pin(work),Box::pin(endless2_peer(&mut peer,&mut world,EndlessFault::None,native_started)));
        socket.await.unwrap();
        let batch=batch.unwrap();
        assert_eq!(batch.results.len(),1);
        let row=&batch.results[0];
        assert_eq!(row.kind,Kind::Completed,"{}",row.detail);
        assert_eq!(row.done,1);
        assert!(batch.remaining.is_empty());
        assert_eq!(trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),[23901,23911]);
        assert!(!trace.commands.iter().any(|c|matches!(*c,20062|20001|20028|20019|20005|20022|23904|23906|23908|23909)));

        let path=source.join("diamond_spending.sqlite3");
        let receipts=endless2_rows(&path);
        assert_eq!(receipts.len(),1);
        assert_eq!(receipts[0]["state"],"complete");
        let before=&receipts[0]["before"];
        assert_eq!(before["options"],options);
        let mut derived=options.clone();
        derived["daily_only"]=json!(true);
        derived["resume_only"]=json!(false);
        assert_eq!(before["derived"],derived);
        let evidence=&before["source"];
        assert_eq!(evidence["scheduler"]["scheduleId"],reservation.id);
        assert_eq!(evidence["scheduler"]["attempt"],reservation.attempt);
        assert_eq!(evidence["scheduler"]["accountId"],account.id);
        assert_eq!(evidence["scheduler"]["rid"],role.rid);
        assert_eq!(evidence["scheduler"]["server"],role.server_id);
        assert_eq!(evidence.get("daily"),Some(&Value::Null));
        let identity=crate::spending::identity(&account.account,account.channel.id(),role.rid,&role.server_id).unwrap();
        let journal=crate::economic::Journal::for_role(&path,&identity,role.rid,&role.server_id).unwrap();
        assert!(!journal.endless2_pending().unwrap());
        assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);
        assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected);
        assert_eq!(fs::read(accounts).unwrap(),account_bytes);
    }
}
