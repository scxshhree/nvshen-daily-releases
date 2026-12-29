use super::*;
use std::sync::{Arc,atomic::{AtomicUsize,Ordering},mpsc};
use crate::economic::interstellar_sql_observer as observer;
struct BusyProof{busy:Arc<AtomicUsize>,locked:Arc<AtomicUsize>,done:mpsc::Receiver<()>}
impl BusyProof{fn finish(self){self.done.recv_timeout(Duration::from_secs(5)).unwrap();assert_eq!(self.busy.load(Ordering::SeqCst),1,"release must follow actual final Connection SQLITE_BUSY");assert_eq!(self.locked.load(Ordering::SeqCst),1,"the same Connection must acquire BEGIN IMMEDIATE");}}
fn observe(target:PathBuf,change:Box<dyn FnOnce(&Connection)+Send>)->BusyProof{
    let busy=Arc::new(AtomicUsize::new(0));let signal=busy.clone();let locked=Arc::new(AtomicUsize::new(0));let acquired=locked.clone();let(done,wait)=mpsc::channel();let holder_path=target.clone();
    observer::arm(target,Box::new(move|production|{
        assert!(production.is_autocommit());let holder=Connection::open_with_flags(&holder_path,OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();holder.execute_batch("BEGIN EXCLUSIVE").unwrap();let(release,blocked)=mpsc::channel();let(committed,joined)=mpsc::channel();
        std::thread::spawn(move||{blocked.recv_timeout(Duration::from_secs(5)).expect("holder must be released by actual SQLite busy");change(&holder);holder.execute_batch("COMMIT").unwrap();committed.send(()).unwrap();done.send(()).unwrap();});
        Box::new(move|left|{assert_eq!(signal.fetch_add(1,Ordering::SeqCst),0);release.send(()).unwrap();joined.recv_timeout(left).expect("holder must commit within original remaining five-second SQL budget");})
    }),Box::new(move|production|{assert!(!production.is_autocommit());assert_eq!(acquired.fetch_add(1,Ordering::SeqCst),0);}));BusyProof{busy,locked,done:wait}
}
#[derive(Clone,Debug,PartialEq)]
struct Image{sql:String,columns:Vec<String>,rows:Vec<Vec<rusqlite::types::Value>>,bindings:Vec<Vec<rusqlite::types::Value>>,binding_sql:String}
fn normalized(sql:&str)->String{sql.split_whitespace().collect::<String>().to_ascii_uppercase().replace("IFNOTEXISTS","")}
impl Image{
    fn capture(path:&Path)->Self{let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql=db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='entries'",[],|row|row.get(0)).unwrap();
        let columns=db.prepare("PRAGMA table_info(entries)").unwrap().query_map([],|row|row.get::<_,String>(1)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();let mut statement=db.prepare("SELECT rowid,* FROM entries ORDER BY rowid").unwrap();let count=statement.column_count();let rows=statement.query_map([],|row|(0..count).map(|column|row.get(column)).collect::<rusqlite::Result<Vec<_>>>()).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert_eq!(rows.len(),1);let binding_sql=db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='entry_role_bindings_v1'",[],|r|r.get(0)).unwrap();let bindings=db.prepare("SELECT * FROM entry_role_bindings_v1 ORDER BY rowid").unwrap().query_map([],|r|(0..3).map(|i|r.get(i)).collect::<rusqlite::Result<Vec<_>>>()).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();Self{sql,columns,rows,bindings,binding_sql}}
    fn install(&self,db:&Connection){assert!(!db.is_autocommit());let sql:String=db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='entries'",[],|row|row.get(0)).unwrap();assert_eq!(normalized(&sql),normalized(&self.sql));let count:u32=db.query_row("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap();assert_eq!(count,0);
        let names=std::iter::once("rowid".to_owned()).chain(self.columns.iter().map(|name|format!("\"{name}\""))).collect::<Vec<_>>().join(",");let placeholders=vec!["?";self.columns.len()+1].join(",");for row in &self.rows{assert_eq!(db.execute(&format!("INSERT INTO entries ({names}) VALUES ({placeholders})"),rusqlite::params_from_iter(row.iter())).unwrap(),1);}db.execute_batch(&self.binding_sql).unwrap();for row in &self.bindings{assert_eq!(db.execute("INSERT INTO entry_role_bindings_v1 VALUES (?,?,?)",rusqlite::params_from_iter(row.iter())).unwrap(),1);}}
}
#[tokio::test]
async fn interstellar_actual_sql_busy_rechecks_original_current_source_after_wait_before_any_socket_write(){
    let _reset=observer::Reset;let f=fixture(options(),7,None,NOW).await;let source=f.source.join("task_params.json");let mut changed:Value=serde_json::from_slice(&fs::read(&source).unwrap()).unwrap();changed["future"]["changed-during-real-busy"]=json!(true);
    let proof=observe(f.source.join("diamond_spending.sqlite3"),Box::new(move|_|fs::write(&source,serde_json::to_vec(&changed).unwrap()).unwrap()));let run=execute(f,World::new(7),Fault::None).await;proof.finish();
    assert!(run.trace.writes.is_empty());assert_eq!(result(&run).done,0);assert_ne!(result(&run).kind,Kind::Completed);let records=parsed(&run);assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"not_sent");assert!(records[0]["wire"].is_null());assert!(records[0]["known"].is_null());
}
#[tokio::test]
async fn interstellar_actual_sql_busy_sees_byte_exact_late_same_role_economic_owner_and_allows_other_role(){
    for rid in[7,8]{let _reset=observer::Reset;let donor=tempfile::tempdir().unwrap();let path=donor.path().join("diamond_spending.sqlite3");let mut policy=crate::spending::Policy::default();policy.day_limit=1000;policy.reserve=0;policy.categories.insert("other".into(),1000);
        let gate=crate::spending::Gate::new(&path,"original-late-economic-alias","gjx",rid,"ns_300",policy).unwrap();let _permit=gate.begin("other",50,10000,i64::from(NOW),crate::spending::Options::default()).unwrap();let image=Image::capture(&path);let injected=image.clone();
        let f=fixture(options(),7,None,NOW).await;let target=f.source.join("diamond_spending.sqlite3");let proof=observe(target.clone(),Box::new(move|db|injected.install(db)));let run=execute(f,World::new(7),Fault::None).await;proof.finish();let retained=Image::capture(&target);assert_eq!(retained.columns,image.columns);assert_eq!(retained.rows,image.rows);assert_eq!(retained.bindings,image.bindings);assert_eq!(normalized(&retained.sql),normalized(&image.sql));
        if rid==7{assert!(run.trace.writes.is_empty());assert_eq!(result(&run).done,0);assert_eq!(parsed(&run)[0]["state"],"not_sent");}else{assert_eq!(result(&run).done,1);assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(parsed(&run)[0]["state"],"complete");}
    }
}
