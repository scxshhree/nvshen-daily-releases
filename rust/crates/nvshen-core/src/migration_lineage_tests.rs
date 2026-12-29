use super::*;
use serde_json::json;
use std::fs;

#[test]
fn lineage_keeps_native_entry_bindings_and_refuses_orphaned_bindings() {
    use crate::spending::{Error, Gate, Options, Policy};
    let temp = tempfile::tempdir().unwrap();
    let legacy = temp.path().join("legacy");
    fs::create_dir(&legacy).unwrap();
    let path = legacy.join("diamond_spending.sqlite3");
    let gate = Gate::new(&path, "fixture-alias", "gjx", 7, "ns_300", Policy::default()).unwrap();
    let at = chrono::Utc::now().timestamp();
    let mut debit = gate.begin("dispatch", 30, 5000, at, Options::default()).unwrap();
    debit.mark_sent(at).unwrap();
    drop(debit);
    let original = fs::read(&path).unwrap();
    capture_databases(temp.path(), Some(&legacy), &mut Capture::new()).unwrap();
    verify_databases(temp.path(), Some(&legacy)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
    let alias = Gate::new(&path, "other-fixture-alias", "gjx", 7, "ns_300", Policy::default()).unwrap();
    assert!(matches!(alias.begin("dispatch", 30, 5000, at + 86400, Options::default()), Err(Error::Pending)));

    Connection::open(&path).unwrap().execute_batch("DELETE FROM entries;").unwrap();
    let damaged = fs::read(&path).unwrap();
    assert!(capture_databases(temp.path(), Some(&legacy), &mut Capture::new()).is_err());
    assert!(verify_databases(temp.path(), Some(&legacy)).is_err());
    assert_eq!(fs::read(&path).unwrap(), damaged);
}
struct Fixture{_temp:tempfile::TempDir,root:PathBuf,db:Connection,raw:String,cipher:String,portable:Zeroizing<Vec<u8>>}
impl Fixture{fn new()->Self{
    let temp=tempfile::tempdir().unwrap();let root=temp.path().join("generation");fs::create_dir(&root).unwrap();fs::create_dir(root.join("legacy")).unwrap();
    let cipher=crate::credentials::protect(br#"{"secret":"source-only","future":0,"disabled":false}"#).unwrap();
    let raw=serde_json::to_string(&json!({"source":{"settingsPath":"/data/user/0/old/settings-v1.protected","source":"/data/user/0/old/legacy","protected":STANDARD.encode(cipher.as_bytes())},"state":"wire_entered","day":20774,"rid":7,"server":"ns_300"})).unwrap();
    let db=Connection::open(root.join("legacy/diamond_spending.sqlite3")).unwrap();db.execute_batch("CREATE TABLE original_attempts (id TEXT PRIMARY KEY, record_json TEXT NOT NULL)").unwrap();db.execute("INSERT INTO original_attempts VALUES ('unknown',?)",[&raw]).unwrap();
    let mut capture=Capture::new();capture.record(Database::Spending,&raw).unwrap();let portable=capture.finish().unwrap();install(&root,&root.join("legacy"),&portable,None).unwrap();Self{_temp:temp,root,db,raw,cipher,portable}
}}
fn foreign_provider(_: &str)->std::result::Result<Zeroizing<Vec<u8>>,crate::credentials::Error>{Err(crate::credentials::Error::Unsupported)}

#[test]fn lineage_real_sqlite_exact_authenticated_record_replays_dpapi_at_foreign_provider_boundary(){
    let f=Fixture::new();let before=fs::read(f.root.join("legacy/diamond_spending.sqlite3")).unwrap();
    assert!(historical_unprotect_with(&f.cipher,foreign_provider).is_err());
    let raw:String=f.db.query_row("SELECT record_json FROM original_attempts WHERE id='unknown'",[],|r|r.get(0)).unwrap();
    with_record(&f.db,&raw,||{
        assert!(active());let plain=historical_unprotect_with(&f.cipher,foreign_provider).unwrap();assert_eq!(plain.as_slice(),br#"{"secret":"source-only","future":0,"disabled":false}"#);
        assert!(historical_absolute(Path::new("/data/user/0/old/legacy")));assert!(!historical_absolute(Path::new("/data/user/0/foreign/legacy")));
        assert_eq!(historical_join(Path::new("/data/user/0/old/legacy"),&["story_sweep_receipts","role.json"]).unwrap().to_str(),Some("/data/user/0/old/legacy/story_sweep_receipts/role.json"));Ok::<_,String>(())
    },|e|e).unwrap();assert!(!active());assert_eq!(fs::read(f.root.join("legacy/diamond_spending.sqlite3")).unwrap(),before);
}
#[test]fn lineage_unknown_record_altered_day_or_alias_does_not_borrow_original_plaintext(){let f=Fixture::new();let altered=f.raw.replace("20774","20775");with_record(&f.db,&altered,||{assert!(active());assert!(historical_unprotect_with(&f.cipher,foreign_provider).is_err());Ok::<_,String>(())},|e|e).unwrap();assert!(historical_unprotect_with(&f.cipher,foreign_provider).is_err());}
#[test]fn lineage_copied_same_row_without_manifest_never_gains_historical_scope(){let f=Fixture::new();let other=tempfile::tempdir().unwrap();fs::create_dir(other.path().join("legacy")).unwrap();fs::copy(f.root.join("legacy/diamond_spending.sqlite3"),other.path().join("legacy/diamond_spending.sqlite3")).unwrap();let db=Connection::open(other.path().join("legacy/diamond_spending.sqlite3")).unwrap();with_record(&db,&f.raw,||{assert!(!active());assert!(historical_unprotect_with(&f.cipher,foreign_provider).is_err());Ok::<_,String>(())},|e|e).unwrap();}
#[test]fn lineage_same_protected_manifest_copied_to_other_physical_generation_is_rejected(){let f=Fixture::new();let other=tempfile::tempdir().unwrap();fs::create_dir(other.path().join("legacy")).unwrap();fs::copy(f.root.join("legacy/diamond_spending.sqlite3"),other.path().join("legacy/diamond_spending.sqlite3")).unwrap();fs::copy(f.root.join(LEAF),other.path().join(LEAF)).unwrap();let db=Connection::open(other.path().join("legacy/diamond_spending.sqlite3")).unwrap();let mut called=false;assert!(with_record(&db,&f.raw,||{called=true;Ok::<_,String>(())},|e|e).is_err());assert!(!called);}
#[test]fn lineage_same_file_manifest_bytes_changed_inside_scope_fail_before_result_is_returned(){let f=Fixture::new();let old=fs::read(f.root.join(LEAF)).unwrap();let result=with_record(&f.db,&f.raw,||{let mut changed=old.clone();changed.push(b'!');fs::write(f.root.join(LEAF),changed).unwrap();Ok::<_,String>(())},|e|e);assert!(result.is_err());assert!(!active());}
#[test]fn lineage_exact_cipher_hash_mismatch_and_duplicate_records_are_rejected_before_install(){let f=Fixture::new();for mutate in[0,1]{let mut value:serde_json::Value=serde_json::from_slice(&f.portable).unwrap();if mutate==0{let key=value["ciphers"].as_object().unwrap().keys().next().unwrap().clone();value["ciphers"][&key]["original"]=json!("dpapi-user-v1:AA==");}else{let row=value["records"][0].clone();value["records"].as_array_mut().unwrap().push(row);}let root=tempfile::tempdir().unwrap();fs::create_dir(root.path().join("legacy")).unwrap();assert!(install(root.path(),&root.path().join("legacy"),&serde_json::to_vec(&value).unwrap(),None).is_err());assert!(!root.path().join(LEAF).exists());}}
#[test]fn lineage_source_capture_rejects_corrupt_embedded_dpapi_and_parent_traversal_is_never_absolute(){let mut c=Capture::new();assert!(c.record(Database::Spending,r#"{"protected":"dpapi-user-v1:AA=="}"#).is_err());for p in[r"G:\old\..\secret",r"G:relative",r"\\.\PhysicalDrive0",r"\\?\G:\old\..\secret","/data/../secret"]{assert!(!portable_absolute(p),"{p}");}for p in[r"G:\old\legacy",r"\\?\G:\old\legacy",r"\\server\share\legacy","/data/user/0/app/legacy"]{assert!(portable_absolute(p),"{p}");}}
#[test]fn lineage_nested_scope_and_error_cleanup_never_leave_historical_authority(){let f=Fixture::new();let result=with_record(&f.db,&f.raw,||{assert!(active());with_record(&f.db,&f.raw,||{assert!(active());Err::<(),String>("expected".into())},|e|e)?;Ok(())},|e|e);assert!(result.is_err());assert!(!active());}
#[test]fn lineage_database_wrapper_rejects_unknown_or_malformed_canonical_rows_without_changing_sqlite(){
    for foreign in [false,true]{let temp=tempfile::tempdir().unwrap();let legacy=temp.path().join("legacy");fs::create_dir(&legacy).unwrap();let path=legacy.join("diamond_spending.sqlite3");let db=Connection::open(&path).unwrap();
        if foreign{db.execute_batch("CREATE TABLE unknown_saved_user_data (payload TEXT); INSERT INTO unknown_saved_user_data VALUES ('keep this')").unwrap();}
        else{db.execute_batch("CREATE TABLE trial_training_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)").unwrap();db.execute("INSERT INTO trial_training_attempts_v1 VALUES ('attempt',?,?,?)",rusqlite::params!["a".repeat(64),"b".repeat(64),r#"{"before":{},"state":"wire_entered"}"#]).unwrap();}drop(db);let before=fs::read(&path).unwrap();let mut capture=Capture::new();assert!(capture_databases(temp.path(),Some(&legacy),&mut capture).is_err());assert_eq!(fs::read(&path).unwrap(),before);assert!(!temp.path().join(LEAF).exists());}
}
