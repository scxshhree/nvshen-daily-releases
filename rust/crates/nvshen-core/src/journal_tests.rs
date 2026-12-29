//! Storage tests only. These fixtures never create native draw/settlement authority.
use super::*;
#[path="recruit195_transaction_tests.rs"]
mod shared_sql195;
#[path="storage163_journal_fixture.rs"]
mod native_storage163;
use std::sync::{Arc, atomic::{AtomicBool, AtomicUsize, Ordering}, mpsc};

struct Database {
    _directory: tempfile::TempDir,
    path: PathBuf,
    db: Connection,
}
fn database() -> Database {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("diamond_spending.sqlite3");
    let db = Connection::open(&path).unwrap();
    create(&db).unwrap();
    Database { _directory:directory,path,db }
}
fn clock() -> Fact {
    let codec = Codec::bundled().unwrap();
    let data = json!({"time":1_794_477_600u32});
    let body = crate::codec::encode_fields(&codec.schema.recv["1199"],&data,0).unwrap();
    Fact::capture(&Packet { sequence:1,command:1199,body:body.into(),
        data:Some(data),tail:Vec::new().into() }).unwrap()
}
fn cleanup_before(path: &std::path::Path, account: &str, rid: u32) -> Before {
    native_storage163::before(path,account,rid)
}
fn insert_reserved(db: &Connection, before: &Before) {
    db.execute("INSERT INTO recruit_cleanup_attempts_v1 VALUES
        (?,?,?,?,?,?,'reserved',NULL,NULL,NULL,NULL,NULL,NULL,0,1,1)",
        params![before.attempt,before.identity().unwrap(),before.role_key().unwrap(),
            before.day,before.run,encode(before).unwrap()]).unwrap();
}
fn journal(before: &Before) -> Journal {
    Journal::for_role(&before.journal,&before.identity().unwrap(),before.rid,&before.server).unwrap()
}
fn phase(before: &Before, name: &str) -> Phase {
    native_storage163::phase(before,name)
}

#[test]
fn daily_recheck_requires_unspent_quota_progress_roster_and_original_wire() {
    let fixture=database();
    let mut before=cleanup_before(&fixture.path,"test",91);
    before.timestamp=1797794681;
    before.day=20808;
    before.family="draw".into();
    before.amount=0;
    before.request=json!({"group_id":300,"recruit_type":1,"times":1});
    before.proposal=json!({"originalOptions":{"allow_gold":false},"consumption":{"Free":{"remaining_before":1,"next_free_at":0}}});
    let pool=json!({"recruit_list":[{"group_id":300,"draw_list":[{"times":1,"kv_list":[{"key":4,"val":1},{"key":5,"val":0}]}]}]});
    let daily=json!({"quest_list":[{"id":90003,"finish":0,"progress":[{"target_val":3,"value":0,"finish":0}]}]});
    let roster=json!({"num":820,"buy_num":0,"partners":[{"partner_id":42,"bid":10101}]});
    let wallet=json!({"gold":1000,"red_gold":0});
    before.original_before=json!({"role":{"data":{"name":"test"}},"pool":{"data":pool},"poolUpdates":[],
        "daily":{"command":10400,"data":daily},"base":[{"data":roster}],"wallet":wallet,
        "consumption":before.proposal["consumption"],"request":before.request});
    let mut readings=vec![];
    for (command,data) in [(1199,json!({"time":before.timestamp+65})),(10301,json!({"rid":91,"srv_id":before.server,"name":"test"})),
        (10302,wallet),(23200,pool),(10400,daily),(11025,roster)] {
        readings.push(Fact{command,data,sequence:if command==1199{100}else{readings.len() as u64},body:vec![],body_sha256:String::new()});
    }
    assert_eq!(daily_recheck::observed(&before,&readings).unwrap(),"free_daily_unchanged");
    let mut refreshed = readings.clone();
    refreshed[0].data["time"] = json!(1797800400);
    assert_eq!(daily_recheck::observed(&before,&refreshed).unwrap(),"free_cycle_expired_no_progress");
    for (idx,path,new) in [(0,"/time",1797868800),(1,"/rid",92),(2,"/gold",999),
        (3,"/recruit_list/0/draw_list/0/kv_list/0/val",0),(4,"/quest_list/0/progress/0/value",1),(5,"/partners/0/partner_id",43)] {
        let mut changed=readings.clone();
        *changed[idx].data.pointer_mut(path).unwrap()=json!(new);
        assert!(daily_recheck::observed(&before,&changed).is_err(),"{path}");
    }
    let kv=&mut readings[3].data["recruit_list"][0]["draw_list"][0]["kv_list"];
    kv[0]["val"]=json!(0);kv[1]["val"]=json!(1797886800);
    readings[4].data["quest_list"][0]["progress"][0]["value"]=json!(1);
    assert!(daily_recheck::observed(&before,&readings).is_err());
    readings[5].data["partners"].as_array_mut().unwrap().push(json!({"partner_id":43,"bid":10101}));
    assert_eq!(daily_recheck::observed(&before,&readings).unwrap(),"free_daily_progress");
    before.request=json!({"group_id":300,"recruit_type":4,"times":1});
    before.proposal["consumption"]=json!({"OwnedItem":{"base_id":10403,"quantity":1}});
    before.original_before["request"]=before.request.clone();
    before.original_before["consumption"]=before.proposal["consumption"].clone();
    before.original_before["pool"]["data"]=readings[3].data.clone();
    before.original_before["bag"]=json!([{"data":{"item_list":[{"base_id":10403,"quantity":2}]}}]);
    let mut page=readings[3].clone();
    page.command=10500;
    page.data=json!({"item_list":[{"base_id":10403,"quantity":1}]});
    readings.push(page);
    assert_eq!(daily_recheck::observed(&before,&readings).unwrap(),"ticket_daily_progress");
    readings[6].data["item_list"][0]["quantity"]=json!(2);
    assert!(daily_recheck::observed(&before,&readings).is_err());
    readings[6].data["item_list"][0]["quantity"]=json!(1);
    let mut earlier=vec![readings[1].clone(),readings[4].clone(),readings[2].clone(),readings[0].clone()];
    earlier[3].data["time"]=json!(before.timestamp+30);
    readings[2].data["gold"]=json!(980);
    assert!(daily_recheck::observed(&before,&readings).is_err());
    assert_eq!(daily_recheck::observed_at(&before,&readings,Some(&earlier)).unwrap(),"ticket_daily_progress");
    earlier[1].data["quest_list"][0]["progress"][0]["value"]=json!(0);
    assert!(daily_recheck::observed_at(&before,&readings,Some(&earlier)).is_err());
    readings[2].data["gold"]=json!(1000);
    before.amount=220;
    assert!(daily_recheck::observed(&before,&readings).is_err());
}

#[test]
fn recruit111_storage_exact_draw_and_cleanup_namespaces_have_real_indexes() {
    let fixture = database();
    schema(&fixture.db).unwrap();
    for table in [DRAW,CLEANUP] {
        assert!(table_present(&fixture.db,table).unwrap());
        let count: u32 = fixture.db.query_row("SELECT COUNT(*) FROM sqlite_master
            WHERE type='index' AND tbl_name=?",[table],|row|row.get(0)).unwrap();
        assert_eq!(count,3);
    }
    assert!(rows(&fixture.db).unwrap().is_empty());
}

#[test]
fn recruit111_storage_view_impostor_is_not_recreated() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE VIEW recruit_draw_attempts_v1 AS SELECT 1 AS id").unwrap();
    assert_eq!(schema(&db),Err(Error::Storage));
    assert!(create(&db).is_err());
    let kind: String = db.query_row("SELECT type FROM sqlite_master WHERE name=?",[DRAW],|row|row.get(0)).unwrap();
    assert_eq!(kind,"view");
}

#[test]
fn recruit111_storage_case_variant_names_never_hide_pending_or_execute_triggers() {
    for table in [DRAW,CLEANUP,"entries"] {
        for view in [false,true] {
            for variant in [table.to_ascii_uppercase(),format!("{}{}",table[..1].to_ascii_uppercase(),&table[1..])] {
                let db=Connection::open_in_memory().unwrap();
                if view {db.execute_batch(&format!("CREATE VIEW {variant} AS SELECT 1 AS id")).unwrap();}
                else {db.execute_batch(&format!("CREATE TABLE {variant}(id TEXT PRIMARY KEY,state TEXT);
                    INSERT INTO {variant} VALUES ('original-pending','wire_entered')")).unwrap();}
                let before:String=db.query_row("SELECT group_concat(name||':'||type||':'||sql,';') FROM sqlite_master",[],|row|row.get(0)).unwrap();
                let count=if view {None}else{Some(db.query_row(&format!("SELECT state FROM {variant} WHERE id='original-pending'"),[],|row|row.get::<_,String>(0)).unwrap())};
                assert_eq!(schema(&db),Err(Error::Storage));assert!(create(&db).is_err());
                assert_eq!(db.query_row("SELECT group_concat(name||':'||type||':'||sql,';') FROM sqlite_master",[],|row|row.get::<_,String>(0)).unwrap(),before);
                if let Some(count)=count {assert_eq!(db.query_row(&format!("SELECT state FROM {variant} WHERE id='original-pending'"),[],|row|row.get::<_,String>(0)).unwrap(),count);}
            }
        }
    }
}

#[test]
fn recruit111_storage_wrong_affinity_or_generated_column_is_not_accepted() {
    for replacement in ["day TEXT NOT NULL","day INTEGER NOT NULL,hidden INTEGER GENERATED ALWAYS AS (1)"] {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&table_sql(DRAW).unwrap().replace("day INTEGER NOT NULL",replacement)).unwrap();
        assert_eq!(schema(&db),Err(Error::Storage));
    }
}

#[test]
fn recruit111_storage_missing_wrong_or_partial_index_is_not_repaired() {
    for sql in [
        "DROP INDEX recruit_draw_attempts_v1_role_state",
        "DROP INDEX recruit_draw_attempts_v1_role_state;
         CREATE INDEX recruit_draw_attempts_v1_role_state ON recruit_draw_attempts_v1(identity,state)",
        "DROP INDEX recruit_draw_attempts_v1_role_state;
         CREATE INDEX recruit_draw_attempts_v1_role_state ON recruit_draw_attempts_v1(role_key,state) WHERE state='reserved'",
    ] {
        let fixture = database();
        fixture.db.execute_batch(sql).unwrap();
        assert_eq!(schema(&fixture.db),Err(Error::Storage));
        assert!(create(&fixture.db).is_err());
    }
}

#[test]
fn recruit111_storage_additional_index_and_trigger_are_rejected() {
    for sql in [
        "CREATE INDEX unexpected_recruit_index ON recruit_draw_attempts_v1(day)",
        "CREATE TRIGGER unexpected_recruit_trigger AFTER INSERT ON recruit_cleanup_attempts_v1 BEGIN SELECT 1; END",
        "CREATE TRIGGER unexpected_entries_trigger AFTER INSERT ON entries BEGIN SELECT 1; END",
    ] {
        let fixture = database();
        fixture.db.execute_batch(sql).unwrap();
        assert_eq!(schema(&fixture.db),Err(Error::Storage));
    }
    let db=Connection::open_in_memory().unwrap();
    db.execute_batch(ENTRIES_SQL).unwrap();
    db.execute_batch("CREATE TRIGGER preserve_old_confirmation BEFORE UPDATE ON entries
        BEGIN SELECT RAISE(ABORT,'must-not-reconfirm'); END;").unwrap();
    assert_eq!(schema(&db),Ok(()));
    assert!(rows(&db).unwrap().is_empty());
    assert_eq!(create(&db),Err(Error::Storage));
    assert!(!table_present(&db,DRAW).unwrap());
    assert!(!table_present(&db,CLEANUP).unwrap());
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM sqlite_master WHERE
        type='trigger' AND name='preserve_old_confirmation'",[],|row|row.get(0)).unwrap(),1);
}

#[test]
fn recruit111_storage_cleanup_pending_blocks_same_role_alias_and_reopened_journal() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    insert_reserved(&fixture.db,&before);
    assert_eq!(check_pending_in(&fixture.db,&journal(&before)),Err(Error::Pending));
    let alias = cleanup_before(&fixture.path,"alias-account",91);
    assert_ne!(before.identity().unwrap(),alias.identity().unwrap());
    let reopened = Connection::open(&fixture.path).unwrap();
    assert_eq!(check_pending_in(&reopened,&journal(&alias)),Err(Error::Pending));
    let pending = journal(&alias).recruit_pending().unwrap();
    assert_eq!(pending.len(),1);
    assert_eq!(pending[0]["replayAuthorized"],false);
    assert_eq!(pending[0]["resumableOwnerEstablished"],false);
}

#[test]
fn recruit111_storage_identity_scope_blocks_even_different_supplied_role() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    insert_reserved(&fixture.db,&before);
    let owner = super::super::role_owner::RoleOwner::capture(&before.identity().unwrap(),92,&before.server).unwrap();
    assert_eq!(check_role_reservation(&fixture.db,&owner),Err(Error::Pending));
}

#[test]
fn recruit111_storage_pending_has_no_current_day_filter() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    insert_reserved(&fixture.db,&before);
    let mut next_day = before.clone();
    next_day.timestamp += 86_400;
    next_day.day += 1;
    assert_eq!(check_pending_in(&fixture.db,&journal(&next_day)),Err(Error::Pending));
}

#[test]
fn recruit111_storage_unrelated_role_does_not_hide_corruption() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"other",99);
    insert_reserved(&fixture.db,&before);
    fixture.db.execute("UPDATE recruit_cleanup_attempts_v1 SET before_json='{}'",[]).unwrap();
    let selected = cleanup_before(&fixture.path,"selected",91);
    assert_eq!(check_pending_in(&fixture.db,&journal(&selected)),Err(Error::Storage));
}

#[test]
fn recruit111_storage_duplicate_pending_role_alias_is_invalid() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    let alias = cleanup_before(&fixture.path,"alias",91);
    insert_reserved(&fixture.db,&before);
    insert_reserved(&fixture.db,&alias);
    assert!(matches!(rows(&fixture.db),Err(Error::Storage)));
}

#[test]
fn recruit111_storage_malformed_foreign_diamond_row_is_rejected() {
    let fixture = database();
    fixture.db.execute("INSERT INTO entries VALUES ('foreign',?,1,'other',220,NULL,0,'confirmed',1,1)",
        ["a".repeat(64)]).unwrap();
    assert_eq!(validate_storage(&fixture.db,&"b".repeat(64)),Err(Error::Storage));
}

#[test]
fn recruit111_storage_duplicate_json_keys_or_noncanonical_header_are_rejected() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    insert_reserved(&fixture.db,&before);
    let raw = encode(&before).unwrap();
    let duplicate = raw.replacen("{","{\"schema\":1,",1);
    fixture.db.execute("UPDATE recruit_cleanup_attempts_v1 SET before_json=?",[duplicate]).unwrap();
    assert!(matches!(rows(&fixture.db),Err(Error::Storage)));
    fixture.db.execute("UPDATE recruit_cleanup_attempts_v1 SET before_json=?",[format!(" {raw}")]).unwrap();
    assert!(matches!(rows(&fixture.db),Err(Error::Storage)));
}

#[test]
fn recruit111_storage_cleanup_zero_cost_never_has_a_fake_debit_link() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    insert_reserved(&fixture.db,&before);
    assert_eq!(rows(&fixture.db).unwrap().len(),1);
    let count: u32 = fixture.db.query_row("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap();
    assert_eq!(count,0);
    fixture.db.execute("UPDATE recruit_cleanup_attempts_v1 SET debit_id='fake-zero-debit'",[]).unwrap();
    assert!(matches!(rows(&fixture.db),Err(Error::Storage)));
}

#[test]
fn recruit111_storage_all_nonterminal_cleanup_phases_stay_pending() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    insert_reserved(&fixture.db,&before);
    for (version,(column,name)) in [("handoff_json","handed"),("wire_json","wire_entered"),
        ("ack_json","ack"),("known_json","known")].into_iter().enumerate()
    {
        fixture.db.execute(&format!("UPDATE recruit_cleanup_attempts_v1
            SET {column}=?,state=?,version=?"),
            params![encode(&phase(&before,name)).unwrap(),name,version as u32 + 1]).unwrap();
        let stored = rows(&fixture.db).unwrap();
        assert_eq!(stored.len(),1);
        assert!(stored[0].pending());
        assert_eq!(check_pending_in(&fixture.db,&journal(&before)),Err(Error::Pending));
    }
}

#[test]
fn recruit111_storage_partial_wire_cannot_be_recorded_as_not_sent() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    insert_reserved(&fixture.db,&before);
    let invalid = Row { rechecked:false,before:before.clone().into(),before_json:encode(&before).unwrap(),state:"not_sent".into(),
        handoff:Some(phase(&before,"handed")),wire:Some(phase(&before,"wire_entered")),ack:None,
        known:None,terminal:Some(phase(&before,"not_sent")),debit_id:None,version:3 };
    assert_eq!(invalid.phase_state(),Err(Error::Storage));
    fixture.db.execute("UPDATE recruit_cleanup_attempts_v1 SET handoff_json=?,wire_json=?,
        terminal_json=?,state='not_sent',version=3",params![encode(&phase(&before,"handed")).unwrap(),
            encode(&phase(&before,"wire_entered")).unwrap(),encode(&phase(&before,"not_sent")).unwrap()]).unwrap();
    assert!(matches!(rows(&fixture.db),Err(Error::Storage)));
}

#[test]
fn recruit111_storage_phase_attempt_request_and_before_hashes_are_exact() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    insert_reserved(&fixture.db,&before);
    for field in ["attempt","beforeSha256","requestSha256"] {
        let mut broken = serde_json::to_value(phase(&before,"handed")).unwrap();
        broken[field] = json!("wrong");
        fixture.db.execute("UPDATE recruit_cleanup_attempts_v1 SET handoff_json=?,state='handed',version=1",
            [encode(&broken).unwrap()]).unwrap();
        assert!(matches!(rows(&fixture.db),Err(Error::Storage)));
    }
}

#[test]
fn recruit111_storage_same_transaction_rollback_keeps_both_debit_and_attempt_absent() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    let original = journal(&before);
    let result: Result<(),Error> = original.recruit_database(TransactionBehavior::Immediate,||Ok(()),|db| {
        db.execute("INSERT INTO entries VALUES ('debit',?,1,'other',220,NULL,0,'pending',1,1)",
            [before.identity().unwrap()]).map_err(|_| Error::Storage)?;
        insert_reserved(db,&before);
        Err(Error::Proof)
    });
    assert_eq!(result,Err(Error::Proof));
    assert_eq!(fixture.db.query_row("SELECT COUNT(*) FROM entries",[],|row|row.get::<_,u32>(0)).unwrap(),0);
    assert_eq!(fixture.db.query_row("SELECT COUNT(*) FROM recruit_cleanup_attempts_v1",[],
        |row|row.get::<_,u32>(0)).unwrap(),0);
}

#[test]
fn recruit111_storage_failed_postoperation_check_rolls_back_all_changes() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    let valid = Arc::new(AtomicBool::new(true));
    let original = journal(&before);
    let result: Result<(),Error> = original.recruit_database(TransactionBehavior::Immediate,
        ||if valid.load(Ordering::SeqCst) { Ok(()) } else { Err(Error::Changed) },|db| {
            insert_reserved(db,&before);
            valid.store(false,Ordering::SeqCst);
            Ok(())
        });
    assert_eq!(result,Err(Error::Changed));
    assert!(rows(&fixture.db).unwrap().is_empty());
}

fn lock_wait_rechecks(behavior: TransactionBehavior) {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    let valid = Arc::new(AtomicBool::new(true));
    let held = Arc::clone(&valid);
    let path = fixture.path.clone();
    let (ready_tx,ready_rx) = mpsc::channel();
    let writer = matches!(behavior,TransactionBehavior::Immediate);
    let blocker = std::thread::spawn(move || {
        let mut db = Connection::open(path).unwrap();
        let transaction = db.transaction_with_behavior(if writer { TransactionBehavior::Immediate }
            else { TransactionBehavior::Deferred }).unwrap();
        if !writer {
            transaction.query_row("SELECT COUNT(*) FROM entries",[],|row|row.get::<_,u32>(0)).unwrap();
        }
        ready_tx.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        held.store(false,Ordering::SeqCst);
        transaction.commit().unwrap();
    });
    ready_rx.recv().unwrap();
    let checks = AtomicUsize::new(0);
    let operated = AtomicBool::new(false);
    let result: Result<(),Error> = journal(&before).recruit_database(behavior,|| {
        checks.fetch_add(1,Ordering::SeqCst);
        if valid.load(Ordering::SeqCst) { Ok(()) } else { Err(Error::Changed) }
    },|_| { operated.store(true,Ordering::SeqCst); Ok(()) });
    blocker.join().unwrap();
    assert_eq!(result,Err(Error::Changed));
    assert!(checks.load(Ordering::SeqCst) >= 2);
    assert!(!operated.load(Ordering::SeqCst));
    assert!(rows(&fixture.db).unwrap().is_empty());
}

#[test]
fn recruit111_storage_actual_immediate_lock_wait_rechecks_before_writing() {
    lock_wait_rechecks(TransactionBehavior::Immediate);
}

#[test]
fn recruit111_storage_actual_final_exclusive_reader_wait_rechecks_before_writing() {
    lock_wait_rechecks(TransactionBehavior::Exclusive);
}

#[test]
fn recruit111_storage_spending_gate_sees_pending_alias_even_without_a_debit() {
    let fixture = database();
    let before = cleanup_before(&fixture.path,"original",91);
    insert_reserved(&fixture.db,&before);
    let gate = crate::spending::Gate::new(&fixture.path,"alias",&before.channel,before.rid,
        &before.server,crate::spending::Policy::default()).unwrap();
    assert_eq!(check_gate_reservation(&fixture.db,&gate),Err(Error::Pending));
    assert_eq!(fixture.db.query_row("SELECT COUNT(*) FROM entries",[],|row|row.get::<_,u32>(0)).unwrap(),0);
}

#[test]
fn recruit111_storage_actual_old_spending_entry_points_refuse_pending_role_alias_across_days() {
    let fixture=database();let before=cleanup_before(&fixture.path,"original",91);insert_reserved(&fixture.db,&before);
    let gate=crate::spending::Gate::new(&fixture.path,"alias",&before.channel,before.rid,&before.server,
        crate::spending::Policy::default()).unwrap();
    for category in crate::spending::CATEGORIES {
        for timestamp in [before.timestamp,before.timestamp+86_400] {
            assert!(matches!(gate.begin(category,1,1_000_000,timestamp,crate::spending::Options::default()),
                Err(crate::spending::Error::Pending)));
        }
    }
    assert_eq!(fixture.db.query_row("SELECT COUNT(*) FROM entries",[],|row|row.get::<_,u32>(0)).unwrap(),0);
    assert_eq!(rows(&fixture.db).unwrap().len(),1);
}

#[test]
fn recruit111_storage_actual_coin_admission_and_old_role_gates_see_zero_debit_pending() {
    let fixture=database();let before=cleanup_before(&fixture.path,"original",91);insert_reserved(&fixture.db,&before);
    let selected=cleanup_before(&fixture.path,"alias",91);let selected=journal(&selected);
    for domain in [super::super::Domain::Donation,super::super::Domain::EquipmentDaily,super::super::Domain::TowerDaily] {
        assert_eq!(selected.check_admission(domain),Err(Error::Pending));
    }
    assert_eq!(super::super::stonedun::check_journal_reservation(&fixture.db,&selected),Err(Error::Pending));
    let owner=super::super::role_owner::RoleOwner::capture(&selected.identity,91,&before.server).unwrap();
    assert_eq!(super::super::stonedun::check_role_reservation(&fixture.db,&owner),Err(Error::Pending));
    assert_eq!(fixture.db.query_row("SELECT COUNT(*) FROM entries",[],|row|row.get::<_,u32>(0)).unwrap(),0);
}

#[test]
fn recruit111_storage_native_fact_rejects_changed_bytes_data_and_sequence() {
    let original = clock();
    original.validate().unwrap();
    let mut changed = original.clone(); changed.body.push(1);
    assert!(changed.validate().is_err());
    let mut changed = original.clone(); changed.data["time"] = json!(1);
    assert!(changed.validate().is_err());
    let mut changed = original; changed.sequence = 0;
    assert!(changed.validate().is_err());
}

#[test]
fn recruit111_storage_cleanup_selection_requires_positive_unique_owned_ids_and_row_hashes() {
    let fixture = database();
    let original = cleanup_before(&fixture.path,"original",91);
    original.validate().unwrap();
    for request in [json!({"list":[]}),json!({"list":[{"partner_id":0}]}),
        json!({"list":[{"partner_id":71},{"partner_id":71}]})]
    {
        let mut changed = original.clone();
        changed.body = Codec::bundled().unwrap().encode(11076,&request).unwrap();
        changed.request = request;
        assert!(changed.validate().is_err());
    }
    let mut changed = original; changed.proposal["selected"][0]["rawSha256"] = json!("invalid");
    assert!(changed.validate().is_err());
}
