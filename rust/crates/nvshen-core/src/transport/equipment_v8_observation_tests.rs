//! Original protocol packet custody only, never a Step/facts factory; UNRUN.
use super::*;
fn received(sequence:u64,command:u16,value:Value)->Packet{
    let codec=Codec::bundled().unwrap();let body=crate::codec::encode_fields(&codec.schema.recv[&command.to_string()],&value,0).unwrap();let decoded=codec.decode(command,&body).unwrap();
    Packet{sequence,command,body:body.into(),data:Some(decoded.data),tail:decoded.tail.into()}
}
fn daily(ready:bool)->Value{json!({"quest_list":[{"id":90024,"finish":u8::from(ready),"accept_time":1793621877,"progress":[{"id":-7,"finish":u8::from(ready),"target":0,"target_val":1,"value":u32::from(ready),"ext_data":[]}]}]})}
#[test]
fn equipment_v8_readonly_objective_requires_received_complete_10400_and_rejects_forged_ready_json(){
    let pending=received(2,10400,daily(false));let ready=received(3,10400,daily(true));assert!(original_daily_objective(&pending).unwrap().pending());assert!(original_daily_objective(&ready).unwrap().already_ready());
    let mut changed=pending.clone();changed.data=ready.data.clone();assert!(original_daily_objective(&changed).is_err());
    let mut changed=ready.clone();changed.sequence=0;assert!(original_daily_objective(&changed).is_err());
    let mut changed=ready.clone();changed.tail=vec![0].into();assert!(original_daily_objective(&changed).is_err());
    let changed=received(4,10403,daily(true));assert!(original_daily_objective(&changed).is_err());
}
