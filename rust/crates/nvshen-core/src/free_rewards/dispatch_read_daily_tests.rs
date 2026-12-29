use super::*;
use crate::codec;

fn row(finish: u8, value: u32, target: u32) -> Value {
    json!({"id":90020,"finish":finish,"accept_time":1,"progress":[{
        "id":1,"finish":u8::from(value >= target),"target":0,
        "target_val":target,"value":value,"ext_data":[]
    }]})
}

fn packet(rows: Vec<Value>) -> (Codec, Packet) {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let value = json!({"quest_list":rows});
    let body = codec::encode_fields(&codec.schema.recv["10400"],&value,0).unwrap();
    let packet = Packet { sequence:7,command:10400,body:body.into(),data:Some(value),tail:Vec::new().into() };
    (codec,packet)
}

#[test]
fn native_target_val_is_mapped_to_the_runtime_daily_target_without_rewriting_saved_options() {
    let (codec,packet) = packet(vec![row(0,2,3)]);
    assert_eq!(dispatch_planner_row(&codec,&packet).unwrap(),
        json!({"finish":0,"progress":[{"value":2,"target":3}]}));
}

#[test]
fn actual_completed_or_submitted_daily_rows_are_retained_as_non_assignment_states() {
    for finish in [1,2] {
        let (codec,packet) = packet(vec![row(finish,3,3)]);
        assert_eq!(dispatch_planner_row(&codec,&packet).unwrap()["finish"],finish);
    }
}

#[test]
fn empty_missing_duplicate_or_invalid_dispatch_daily_rows_refuse() {
    for rows in [vec![],vec![row(0,0,3),row(0,0,3)],vec![row(3,3,3)]] {
        let (codec,packet) = packet(rows);
        assert!(dispatch_planner_row(&codec,&packet).is_err());
    }
    let mut other = row(0,0,3);
    other["id"] = json!(90024);
    let (codec,packet) = packet(vec![other]);
    assert!(dispatch_planner_row(&codec,&packet).is_err());
}

#[test]
fn missing_repeated_or_zero_target_daily_counters_refuse() {
    for progress in [json!([]),json!([row(0,0,3)["progress"][0],row(0,0,3)["progress"][0]])] {
        let mut value = row(0,0,3);
        value["progress"] = progress;
        let (codec,packet) = packet(vec![value]);
        assert!(dispatch_planner_row(&codec,&packet).is_err());
    }
    let (codec,packet) = packet(vec![row(0,0,0)]);
    assert!(dispatch_planner_row(&codec,&packet).is_err());
}

#[test]
fn a_full_counter_with_unfinished_native_state_does_not_authorize_extra_dispatches() {
    for value in [3,4] {
        let (codec,packet) = packet(vec![row(0,value,3)]);
        assert!(dispatch_planner_row(&codec,&packet).is_err());
    }
}

#[test]
fn daily_packet_body_tail_decoded_data_or_schema_drift_cannot_be_normalized_away() {
    for fault in ["body","tail","data","schema"] {
        let (mut codec,mut packet) = packet(vec![row(0,0,3)]);
        match fault {
            "body" => packet.body = vec![0].into(),
            "tail" => packet.tail = vec![0].into(),
            "data" => packet.data.as_mut().unwrap()["quest_list"][0]["progress"][0]["value"] = json!(2),
            _ => codec.schema.recv.get_mut("10400").unwrap().clear(),
        }
        assert!(dispatch_planner_row(&codec,&packet).is_err(),"{fault}");
    }
}
