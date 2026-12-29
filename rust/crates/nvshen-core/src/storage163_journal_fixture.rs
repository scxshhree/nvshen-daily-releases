//! Data-only native cleanup fixtures; child of the original journal test module.
use super::*;
use crate::transport::recruit_native_read::cleanup::{storage163_audit,
    storage163_revision,storage163_role_name};

pub(super) fn before(path: &std::path::Path, account: &str, rid: u32) -> Before {
    let native = storage163_audit(rid,"test-server");
    let options = native.original_before["pendingIntent"]["options"].clone();
    let identity = crate::spending::identity(account,"test-channel",rid,"test-server").unwrap();
    let directory = path.parent().unwrap();
    let before = Before {schema:1,family:"cleanup".into(),journal:path.into(),account:account.into(),
        channel:"test-channel".into(),rid,server:"test-server".into(),
        run:uuid::Uuid::new_v4().simple().to_string(),attempt:uuid::Uuid::new_v4().simple().to_string(),
        timestamp:1_794_477_600,day:crate::spending::server_day(1_794_477_600).unwrap(),
        source:json!({"settingsPath":directory.join("synthetic-settings.protected"),
            "settingsRevision":storage163_revision(),"source":directory,"account":account,
            "channel":"test-channel","identity":identity,
            "role":{"rid":rid,"server":"test-server","name":storage163_role_name()},
            "options":options,"policySource":{"schema":1,
                "archiveSha256":digest(b"storage163 synthetic archive; no file"),
                "careSha256":digest(b"storage163 synthetic care; no file"),"selected":null}}),
        original_before:native.original_before,proposal:native.proposal,command:11076,
        body:Codec::bundled().unwrap().encode(11076,&native.request).unwrap(),request:native.request,
        clock:Fact::capture(&native.clock).unwrap(),wallet:Some(Fact::capture(&native.wallet).unwrap()),
        amount:0,policy:None};
    before.validate().unwrap();
    before
}

pub(super) fn phase(before: &Before, name: &str) -> Phase {
    let native = storage163_audit(before.rid,&before.server);
    assert_eq!(native.original_before,before.original_before);
    let facts = match name {
        "handed" => json!({"before1197":true}),
        "wire_entered" => native.wire_facts,
        "ack" => native.ack_facts,
        "known" | "complete" => native.known_facts,
        "not_sent" => json!({"wireNeverEntered":true}),
        _ => panic!("unexpected storage163 fixture phase {name}"),
    };
    Phase {attempt:before.attempt.clone(),before_sha256:before.hash().unwrap(),
        request_sha256:digest(&before.body),phase:name.into(),facts}
}

#[test]
fn recruit163_data_only_cleanup_all_valid_phases_replay_without_live_authority() {
    let fixture = database();
    let before = before(&fixture.path,"synthetic-replay",91);
    insert_reserved(&fixture.db,&before);
    let mut phases = Vec::new();
    for (column,name) in [("handoff_json","handed"),("wire_json","wire_entered"),
        ("ack_json","ack"),("known_json","known"),("terminal_json","complete")]
    {
        phases.push(phase(&before,name));
        fixture.db.execute(&format!("UPDATE recruit_cleanup_attempts_v1 SET {column}=?,state=?,version=?"),
            params![encode(phases.last().unwrap()).unwrap(),name,phases.len() as u32]).unwrap();
        let hashes_before=crate::economic::recruit::before_hash_count260();
        let stored = rows(&fixture.db).unwrap();
        assert_eq!(crate::economic::recruit::before_hash_count260()-hashes_before,1);
        assert_eq!(stored.len(),1);
        assert_eq!(stored[0].pending(),name!="complete");
        assert_eq!(fixture.db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
        let canonical=encode(phases.last().unwrap()).unwrap();
        for field in ["attempt","beforeSha256","requestSha256"] {
            let mut broken=serde_json::to_value(phases.last().unwrap()).unwrap();
            broken[field]=json!("changed-phase-link");
            fixture.db.execute(&format!("UPDATE recruit_cleanup_attempts_v1 SET {column}=?"),[encode(&broken).unwrap()]).unwrap();
            assert!(matches!(rows(&fixture.db),Err(Error::Storage)),"{name}:{field}");
            fixture.db.execute(&format!("UPDATE recruit_cleanup_attempts_v1 SET {column}=?"),[&canonical]).unwrap();
        }
        if name=="complete" {
            let mut broken=serde_json::to_value(phases.last().unwrap()).unwrap();
            broken["facts"]["releasedSlots"]=json!(2);
            fixture.db.execute("UPDATE recruit_cleanup_attempts_v1 SET terminal_json=?",[encode(&broken).unwrap()]).unwrap();
            assert!(matches!(rows(&fixture.db),Err(Error::Storage)));
            fixture.db.execute("UPDATE recruit_cleanup_attempts_v1 SET terminal_json=?",[&canonical]).unwrap();
        }
    }
}

#[test]
fn recruit163_data_only_cleanup_rebinding_retains_exact_native_role_scope() {
    let fixture = database();
    for (account,rid) in [("original",91),("alias",91),("foreign",99)] {
        let original = before(&fixture.path,account,rid);
        original.validate().unwrap();
        let mut changed = original;
        changed.original_before["rechecked"]["rid"] = json!(rid+1);
        assert_eq!(changed.validate(),Err(Error::Storage));

        changed.validate_fields().unwrap();
        insert_reserved(&fixture.db,&changed);
        assert!(matches!(rows(&fixture.db),Err(Error::Storage)));
        fixture.db.execute("DELETE FROM recruit_cleanup_attempts_v1",[]).unwrap();
    }

    let mut changed = before(&fixture.path,"changed-native-frame",91);
    changed.original_before["initial"]["frames"][0]["data"]["unexpected"] = json!(1);
    changed.validate_fields().unwrap();
    assert_eq!(changed.validate(),Err(Error::Storage));
    insert_reserved(&fixture.db,&changed);
    assert!(matches!(rows(&fixture.db),Err(Error::Storage)));
}

#[test]
fn cleanup_header_borrow_keeps_exact_original_field_serializers_and_full_record_bytes() {
    let fixture=database();let original=before(&fixture.path,"header-parity",91);
    for altered in [false,true] {
        let mut before=original.clone();
        if altered {
            before.source["future-field"]=json!({"keep":[false,0,"汉字",18446744073709551615u64]});
            before.policy=Some(json!({"future":[0,false]}));
            before.wallet=None;
        }
        let mut full=serde_json::to_value(&before).unwrap();
        let record=full.as_object_mut().unwrap().remove("original_before").unwrap();
        let header=cleanup::cleanup_replay_header(&before).unwrap();
        assert_eq!(header,full);assert_eq!(record,before.original_before);
        assert_eq!(header.as_object().unwrap().len(),20);
        assert!(!header.as_object().unwrap().contains_key("original_before"));
        assert_eq!(serde_json::to_vec(&record).unwrap(),serde_json::to_vec(&before.original_before).unwrap());
        assert!(record["initial"]["frames"].as_array().unwrap().len()>10);
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        let mut invalid_path=original.clone();
        invalid_path.journal=std::ffi::OsString::from_wide(&[0xd800]).into();
        assert!(serde_json::to_value(&invalid_path).is_err());
        assert_eq!(cleanup::cleanup_replay_header(&invalid_path),Err(Error::Storage));
    }
}

#[test]
fn cleanup_header_borrow_matches_original_native_replay_at_every_complete_phase() {
    use crate::transport::recruit_native_read::cleanup as replay;
    let fixture=database();let before=before(&fixture.path,"header-all-phases",91);
    let full=serde_json::to_value(&before).unwrap();let header=cleanup::cleanup_replay_header(&before).unwrap();
    let phases=["handed","wire_entered","ack","known","complete"].iter()
        .map(|name|serde_json::to_value(phase(&before,name)).unwrap()).collect::<Vec<_>>();
    for count in 0..=phases.len() {
        let supplied=|index:usize|if index<count {Some(&phases[index])}else{None};
        let old=replay::validate_persisted_cleanup(&full,supplied(0),supplied(1),supplied(2),supplied(3),supplied(4));
        let borrowed=replay::validate_persisted_cleanup_record(&header,&before.original_before,supplied(0),supplied(1),supplied(2),supplied(3),supplied(4));
        assert_eq!(old,Ok(()),"original phase {count}");assert_eq!(borrowed,old,"borrowed phase {count}");
    }
    assert_eq!(before.original_before,full["original_before"]);
    // A malformed present phase must still be replayed; it cannot be omitted by
    // the borrowed bridge just because the other phases are already valid.
    let mut wrong=phases[2].clone();wrong["facts"]["written"]=json!(false);
    assert!(replay::validate_persisted_cleanup_record(&header,&before.original_before,Some(&phases[0]),Some(&phases[1]),Some(&wrong),None,None).is_err());
}

#[test]
fn cleanup_header_borrow_rescans_actual_sql_rows_and_rejects_original_record_tampering() {
    use crate::transport::recruit_native_read::cleanup as replay;
    let fixture=database();let original=before(&fixture.path,"header-sql-rescan",91);
    insert_reserved(&fixture.db,&original);let pristine=encode(&original).unwrap();
    assert_eq!(rows(&fixture.db).unwrap().len(),1);
    for fault in ["frame-native-data","foreign-rid","intent-pool","native-roster-claim"] {
        let mut changed=original.clone();
        match fault {
            "frame-native-data"=>changed.original_before["initial"]["frames"][0]["data"]["time"]=json!(1),
            "foreign-rid"=>changed.original_before["rechecked"]["rid"]=json!(92),
            "intent-pool"=>changed.original_before["pendingIntent"]["pool"]=json!(200),
            _=>changed.original_before["nativeRosterTotalKnown"]=json!(true),
        }
        changed.validate_fields().unwrap();
        let full=serde_json::to_value(&changed).unwrap();let header=cleanup::cleanup_replay_header(&changed).unwrap();
        let old=replay::validate_persisted_cleanup(&full,None,None,None,None,None);
        let borrowed=replay::validate_persisted_cleanup_record(&header,&changed.original_before,None,None,None,None,None);
        assert!(old.is_err(),"old {fault}");assert_eq!(borrowed,old,"borrowed {fault}");
        let corrupt=encode(&changed).unwrap();
        fixture.db.execute("UPDATE recruit_cleanup_attempts_v1 SET before_json=? WHERE id=?",params![&corrupt,&original.attempt]).unwrap();
        assert!(matches!(rows(&fixture.db),Err(Error::Storage)),"actual SQL rescan {fault}");
        let retained:String=fixture.db.query_row("SELECT before_json FROM recruit_cleanup_attempts_v1 WHERE id=?",[&original.attempt],|row|row.get(0)).unwrap();
        assert_eq!(retained,corrupt,"scanner must not repair or rewrite the row");
        fixture.db.execute("UPDATE recruit_cleanup_attempts_v1 SET before_json=? WHERE id=?",params![&pristine,&original.attempt]).unwrap();
        assert_eq!(rows(&fixture.db).unwrap().len(),1,"fresh original replay {fault}");
    }
    assert_eq!(fixture.db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
}
