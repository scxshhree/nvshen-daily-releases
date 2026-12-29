use super::*;
fn codec()->Arc<Codec>{Arc::new(Codec::new(crate::PROTOCOL).unwrap())}
#[test]
fn element_protocol_shared_original_cannot_be_mutated_during_the_invocation(){
    let mut original=codec();let held=Original::capture(original.clone());
    assert!(Arc::get_mut(&mut original).is_none());
    for _ in 0..3{assert!(held.current(&original).is_ok());}
    drop(held);assert!(Arc::get_mut(&mut original).is_some());
}
#[test]
fn element_protocol_equal_schema_replacement_cannot_reuse_an_old_immutable_validation(){
    let original=codec();let held=Original::capture(original.clone());assert!(held.current(&original).is_ok());
    let replacement=codec();assert!(validate(&replacement).is_ok());
    assert_eq!(held.current(&replacement),Err(Cause::ScopeChanged));assert!(held.current(&original).is_ok());
}
#[test]
fn element_protocol_invalid_initial_send_or_receive_schema_stays_rejected(){
    for receive in [false,true]{let mut value=Codec::new(crate::PROTOCOL).unwrap();
        if receive{value.schema.recv.remove("10302");}else{value.schema.send.remove("25001");}
        let original=Arc::new(value);let held=Original::capture(original.clone());
        for _ in 0..3{assert_eq!(held.current(&original),Err(Cause::InvalidPacket));}
    }
}
