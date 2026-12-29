//! Test-only real native donor bytes and a real EXCLUSIVE wait. No authority.
use super::*;
use std::sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}};
#[derive(Clone)]
pub(crate) struct NativeTable {table:String,sql:String,rows:Vec<(String,String,String,String)>}
#[inline(never)]
pub(crate) fn original_native(table:&str,rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,NativeTable)>+'_>> {
    Box::pin(original_native_inner(table,rid))
}
async fn original_native_inner(table:&str,rid:u32)->(tempfile::TempDir,NativeTable) {
    let(root,path)=match table {
        "guildbox_attempts_v1"=>{let(root,source)=super::super::guildbox_native_tests::guildbox_real_pending_for_gift_boundary(rid,true).await;(root,source.join("diamond_spending.sqlite3"))},
        "pyramid_attempts_v1"=>super::super::pyramid_native_tests::pyramid_pending_for_arena(rid,true).await,
        _=>panic!("unowned native donor {table}"),
    };
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql:String=db.query_row("SELECT sql FROM sqlite_master WHERE name=?",[table],|row|row.get(0)).unwrap();
    let mut query=db.prepare(&format!("SELECT id,identity,role_key,record_json FROM {table} ORDER BY rowid")).unwrap();
    let rows=query.query_map([],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(rows.len(),1);(root,NativeTable{table:table.into(),sql,rows})
}
pub(crate) enum Change {Foreign(NativeTable),OwnRaw{table:&'static str,column:&'static str}}
pub(crate) struct Armed {entered:Arc<AtomicBool>,committed:Arc<AtomicBool>,worker:Arc<Mutex<Option<std::thread::JoinHandle<()>>>>}
impl Armed {
    pub(crate) fn completed(&self) {
        if let Some(worker)=self.worker.lock().unwrap().take(){worker.join().unwrap();}
        assert!(self.entered.load(Ordering::SeqCst));assert!(self.committed.load(Ordering::SeqCst));
    }
}
impl Drop for Armed {fn drop(&mut self){if let Some(worker)=self.worker.lock().unwrap().take(){worker.join().unwrap();}}}
pub(crate) fn arm(point:&'static str,change:Change)->Armed {
    arm_skipping(point,0,change)
}
pub(crate) fn arm_skipping(point:&'static str,skip:usize,change:Change)->Armed {
    let entered=Arc::new(AtomicBool::new(false));let committed=Arc::new(AtomicBool::new(false));let worker=Arc::new(Mutex::new(None));
    let trace=Armed{entered:entered.clone(),committed:committed.clone(),worker:worker.clone()};
    install(point,skip,change,entered,committed,worker);trace
}
fn install(point:&'static str,skip:usize,change:Change,entered:Arc<AtomicBool>,committed:Arc<AtomicBool>,worker:Arc<Mutex<Option<std::thread::JoinHandle<()>>>>) {
    crate::transport::bossrealm_native::set_reverse_test_hook(point,Box::new(move|path|{
        if skip>0{install(point,skip-1,change,entered,committed,worker);return;}
        let db=Connection::open(path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let boss:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='bossrealm_attempts_v1')",[],|row|row.get(0)).unwrap();assert!(!boss);
        entered.store(true,Ordering::SeqCst);
        *worker.lock().unwrap()=Some(std::thread::spawn(move||{
            std::thread::sleep(Duration::from_millis(180));
            match change {
                Change::Foreign(native)=>{
                    db.execute_batch(&native.sql).unwrap();
                    for row in native.rows {db.execute(&format!("INSERT INTO {} VALUES (?,?,?,?)",native.table),rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
                },
                Change::OwnRaw{table,column}=>{
                    assert!(["heaven_attempts_v1","element_attempts_v1","pyramid_attempts_v1","guildbox_attempts_v1","guildboss_attempts_v1","usegift_attempts_v1","story_sweep_attempts_v1","arena_attempts235_v1","arena_controls_v1","recruit_draw_attempts_v1","recruit_cleanup_attempts_v1"].contains(&table));
                    assert!(["record_json","wire_json"].contains(&column));
                    let changed=db.execute(&format!("UPDATE {table} SET {column}={column}||' ' WHERE rowid=(SELECT MAX(rowid) FROM {table})"),[]).unwrap();assert_eq!(changed,1);
                },
            }
            let boss:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='bossrealm_attempts_v1')",[],|row|row.get(0)).unwrap();assert!(!boss);
            db.execute_batch("COMMIT").unwrap();committed.store(true,Ordering::SeqCst);
        }));
    }));
}

/// Real initial-saved-alias Endless donor for this combined sender matrix.
#[inline(never)]
pub(crate) fn original_endless(rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,NativeTable)>>>{Box::pin(original_endless_inner(rid))}
async fn original_endless_inner(rid:u32)->(tempfile::TempDir,NativeTable){
    let(root,path)=super::super::endless2_native_tests::current_combination::pending_donor(rid).await;
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let table="endless2_attempts_v1";
    let sql:String=db.query_row("SELECT sql FROM sqlite_master WHERE name=?",[table],|row|row.get(0)).unwrap();
    let mut query=db.prepare("SELECT id,identity,role_key,record_json FROM endless2_attempts_v1 ORDER BY rowid").unwrap();
    let rows=query.query_map([],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert_eq!(rows.len(),1);
    (root,NativeTable{table:table.into(),sql,rows})
}
