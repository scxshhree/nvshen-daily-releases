//! Protocol and workflow semantics, definitions UNCOMPILED/UNRUN.
use super::*;
use serde_json::json;
fn row(id:u32,finish:u8)->Value{json!({"id":id,"finish":finish,"progress":[],"accept_time":10})}
fn packet(rows:Vec<Value>)->Packet{
    let codec=Codec::bundled().unwrap();let body=crate::codec::encode_fields(&codec.schema.recv["10400"],&json!({"quest_list":rows}),0).unwrap();let decoded=codec.decode(10400,&body).unwrap();
    Packet{sequence:7,command:10400,body:body.into(),tail:decoded.tail.into(),data:Some(decoded.data)}
}
#[test]
fn daily_v8_native_initial_snapshot_requires_received_whole_unprojected_10400(){
    let codec=Codec::bundled().unwrap();let good=packet(vec![row(90003,1)]);assert_eq!(snapshot(codec,&good).unwrap()[&90003].finish,1);
    for fault in ["sequence","tail","truncated","missing","projection","command"]{
        let mut changed=good.clone();match fault{
            "sequence"=>changed.sequence=0,"tail"=>changed.tail=vec![0].into(),"truncated"=>changed.body=changed.body[..changed.body.len()-1].to_vec().into(),"missing"=>changed.data=None,
            "projection"=>changed.data.as_mut().unwrap()["quest_list"][0]["finish"]=json!(2),_=>changed.command=16400,
        }assert!(snapshot(codec,&changed).is_err(),"{fault}");
    }
}
#[test]
fn daily_v8_initial_snapshot_rejects_known_duplicates_empty_unknown_only_and_invalid_native_counts(){
    let codec=Codec::bundled().unwrap();
    for rows in [vec![],vec![row(12345,2)],vec![row(90003,1),row(90003,2)],vec![row(90003,3)]]{assert!(snapshot(codec,&packet(rows)).is_err());}
    let mut zero=row(90003,0);zero["progress"]=json!([{"id":0,"finish":0,"target":0,"target_val":0,"value":0,"ext_data":[]}]);assert!(snapshot(codec,&packet(vec![zero])).is_err());
    let mut maximum=row(90003,0);maximum["progress"]=json!([{"id":0,"finish":0,"target":0,"target_val":4294967295u32,"value":4294967295u32,"ext_data":[]}]);
    assert_eq!(snapshot(codec,&packet(vec![maximum])).unwrap()[&90003].progress,vec![(u32::MAX,u32::MAX)]);
}
#[test]
fn daily_v8_initial_snapshot_keeps_partial_known_coverage_and_never_credits_missing_objectives(){
    let rows=snapshot(Codec::bundled().unwrap(),&packet(vec![row(90003,2),row(12345,3)])).unwrap();
    assert_eq!(rows.len(),1);assert!(can_skip("recruit",&json!({}),&rows).unwrap());assert!(!can_skip("tower",&json!({}),&rows).unwrap());
    assert!(!can_skip("battlepass",&json!({}),&rows).unwrap());assert!(!can_skip("$finalizer",&json!({}),&rows).unwrap());
}
#[test]
fn daily_v8_initial_daily_ready_and_claimed_skip_only_the_original_consuming_objectives(){
    for finish in [1,2]{let rows=snapshot(Codec::bundled().unwrap(),&packet([90003,90012,90005,90018,90013,90014,90020,90023,90024,90025].into_iter().map(|id|row(id,finish)).collect())).unwrap();
        for key in ["recruit","tower","endless2","guildboss","donate","equipmake"]{assert!(can_skip(key,&json!({}),&rows).unwrap(),"{key}");}
        assert!(!can_skip("date",&json!({}),&rows).unwrap());assert!(can_skip("arena",&json!({"daily_five":false}),&rows).unwrap());assert!(!can_skip("arena",&json!({"daily_five":true}),&rows).unwrap());
        assert!(can_skip("dispatch",&json!({"maintenance":false}),&rows).unwrap());assert!(!can_skip("dispatch",&json!({"maintenance":true}),&rows).unwrap());
        assert!(can_skip("stonedun",&json!({"clear_free":false}),&rows).unwrap());assert!(!can_skip("stonedun",&json!({"clear_free":true}),&rows).unwrap());
    }
    let incomplete=snapshot(Codec::bundled().unwrap(),&packet(vec![row(90003,0)])).unwrap();assert!(!can_skip("recruit",&json!({}),&incomplete).unwrap());
}
