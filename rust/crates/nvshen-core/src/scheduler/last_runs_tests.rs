use super::*;
use crate::batch::{Mode, Row, Snapshot, Status};

#[test]
fn scheduler_account_results_require_the_original_batch_and_target_and_survive_only_definite_nonstart() {
    let root=tempfile::tempdir().unwrap();
    let path=root.path().join("scheduler-v1.json");
    let plans=Store::new(path.clone());
    let original=plans.save(None,edit(None),1000).unwrap();
    assert!(original.rows[0].last_runs.is_empty());
    let id=original.rows[0].id.clone();
    let other=target("saved-b",18);
    let target=target("saved-a",17);
    let reservation=plans.reserve(original.revision.as_deref(),&id,vec![target.clone(),other.clone()],1001,true).unwrap();
    let run=uuid::Uuid::new_v4().to_string();
    let history=uuid::Uuid::new_v4().to_string();
    plans.accepted(&reservation,&run,1001).unwrap();
    let mut state=Snapshot{run_id:Some(run.clone()),mode:Some(Mode::Tasks),rows:vec![Row{
        id:target.account_id.clone(),account:"not exported".into(),channel:crate::login::Channel::Gjx,
        role:crate::accounts::Binding{rid:target.rid,server_id:target.server_id.clone(),name:"not exported".into()},
        status:Status::Completed,phase:String::new(),connected:false,detail:String::new(),results:vec![],
        steps:vec![],remaining:vec![],history_id:Some(history.clone()),history_error:None,resources_queried:2,
    }],..Snapshot::default()};
    let mut second=state.rows[0].clone();
    second.id=other.account_id.clone();second.role.rid=other.rid;second.history_id=None;
    second.status=Status::Cancelled;second.resources_queried=0;state.rows.push(second);
    let bytes=std::fs::read(&path).unwrap();
    for fault in 0..8 {
        let mut wrong=state.clone();
        match fault{0=>wrong.run_id=Some(uuid::Uuid::new_v4().to_string()),1=>wrong.rows[0].id="alias".into(),
            2=>wrong.rows[0].role.rid+=1,3=>wrong.rows[0].role.server_id="ns_301".into(),
            4=>wrong.rows[0].history_id=Some("invalid".into()),5=>wrong.rows[1]=wrong.rows[0].clone(),
            6=>wrong.rows.clear(),_=>{wrong.rows.pop();}}
        assert!(plans.record_batch(&reservation,&run,"completed","done",&wrong,1002).is_err());
        assert_eq!(std::fs::read(&path).unwrap(),bytes);
    }
    plans.record_batch(&reservation,&run,"completed","done",&state,1002).unwrap();
    let restarted=Store::new(path.clone());
    let saved=restarted.snapshot(1003).unwrap();
    let expected=json!([{"accountId":"saved-a","rid":17,"serverId":"ns_300","status":"completed","historyId":history,"resourcesQueried":2},
        {"accountId":"saved-b","rid":18,"serverId":"ns_300","status":"cancelled","historyId":null,"resourcesQueried":0}]);
    assert_eq!(serde_json::to_value(&saved.rows[0]).unwrap()["lastRuns"],expected);
    let closed=std::fs::read(&path).unwrap();
    let original_doc:serde_json::Value=serde_json::from_slice(&closed).unwrap();
    for fault in 0..5 {
        let mut doc=original_doc.clone();
        let rows=doc["rows"][0]["native_last_runs"].as_array_mut().unwrap();
        match fault {0=>rows.clear(),1=>{rows.pop();},2=>rows[1]=rows[0].clone(),3=>rows[0]["rid"]=json!(999),
            _=>{doc["rows"][0].as_object_mut().unwrap().remove("native_last_runs");}}
        let changed=serde_json::to_vec(&doc).unwrap();
        std::fs::write(&path,&changed).unwrap();
        let view=Store::new(path.clone()).snapshot(1003).unwrap();
        assert_eq!(view.rows[0].error.is_some(),fault!=4);
        assert!(view.rows[0].last_runs.is_empty());
        assert_eq!(std::fs::read(&path).unwrap(),changed);
    }
    std::fs::write(&path,&closed).unwrap();
    let next=restarted.reserve(saved.revision.as_deref(),&id,vec![target.clone(),other.clone()],1004,true).unwrap();
    let reserved_bytes=std::fs::read(&path).unwrap();
    assert!(!String::from_utf8(reserved_bytes.clone()).unwrap().contains(&history));
    assert!(restarted.record_batch(&reservation,&run,"completed","late",&state,1004).is_err());
    assert_eq!(std::fs::read(&path).unwrap(),reserved_bytes);
    let restored=restarted.finish(&next,Finish::NotStarted,1005).unwrap();
    assert_eq!(serde_json::to_value(&restored.rows[0]).unwrap()["lastRuns"],expected);
    let replacement=restarted.reserve(restored.revision.as_deref(),&id,vec![target,other],1006,true).unwrap();
    let new_run=uuid::Uuid::new_v4().to_string();
    restarted.accepted(&replacement,&new_run,1006).unwrap();
    let mut partial=state;
    partial.run_id=Some(new_run.clone());
    partial.rows[0].status=Status::Pending;
    partial.rows[0].history_error=Some("could not save history".into());
    restarted.record_batch(&replacement,&new_run,"pending","unconfirmed",&partial,1007).unwrap();
    let pending=Store::new(path).snapshot(1008).unwrap();
    assert!(pending.rows[0].holds_role());
    assert_eq!(pending.rows[0].last_runs.len(),2);
    assert!(pending.rows[0].last_runs[0].history_id.is_none());
    assert_eq!(pending.rows[0].last_runs[0].status,"pending");
}
