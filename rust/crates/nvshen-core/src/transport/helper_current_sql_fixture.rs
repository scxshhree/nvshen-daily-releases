//! Test data are copied from real producers after actual native mutations.
//! No receipt, action, native time or sending permission is manufactured.
use rusqlite::{Connection,OpenFlags,types::Value};
use std::{path::Path,sync::{Arc,atomic::{AtomicUsize,Ordering},mpsc},time::{Duration,Instant}};
#[derive(Clone,Debug,PartialEq)]
pub(crate) struct Image {pub(crate) table:String,sql:String,indexes:Vec<String>,rows:Vec<Vec<Value>>,columns:usize}
pub(crate) fn image(path:&Path,table:&str)->Image {
    assert!(["free_reward_receipts","helper_attempts_v1","blackshop_attempts_v1","guildsecret_attempts_v1","battlepass_runs","entries"].contains(&table));
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql:String=db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name=?",[table],|r|r.get(0)).unwrap();
    let indexes=db.prepare("SELECT sql FROM sqlite_master WHERE type='index' AND tbl_name=? AND sql IS NOT NULL ORDER BY name").unwrap().query_map([table],|r|r.get(0)).unwrap().collect::<rusqlite::Result<Vec<String>>>().unwrap();
    let mut statement=db.prepare(&format!("SELECT rowid,* FROM {table} ORDER BY rowid")).unwrap();let columns=statement.column_count();
    let rows=statement.query_map([],|r|(0..columns).map(|i|r.get(i)).collect::<rusqlite::Result<Vec<Value>>>()).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert!(!rows.is_empty());
    Image{table:table.into(),sql,indexes,rows,columns}
}
impl Image {
    pub(crate) fn install(&self,db:&Connection){
        let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name=?)",[&self.table],|r|r.get(0)).unwrap();
        if !exists {db.execute_batch(&self.sql).unwrap();for sql in &self.indexes{db.execute_batch(sql).unwrap();}}
        else {let sql:String=db.query_row("SELECT sql FROM sqlite_master WHERE name=?",[&self.table],|r|r.get(0)).unwrap();assert_eq!(sql,self.sql);}
        let columns=db.prepare(&format!("PRAGMA table_info({})",self.table)).unwrap().query_map([],|r|r.get::<_,String>(1)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        let names=std::iter::once("rowid".to_owned()).chain(columns.into_iter().map(|name|format!("\"{name}\""))).collect::<Vec<_>>().join(",");
        let placeholders=vec!["?";self.columns].join(",");let sql=format!("INSERT INTO {} ({names}) VALUES ({placeholders})",self.table);
        for row in &self.rows{assert_eq!(db.execute(&sql,rusqlite::params_from_iter(row.iter())).unwrap(),1);}
    }
    pub(crate) fn assert_present(&self,path:&Path){let current=image(path,&self.table);assert_eq!(current.sql,self.sql);assert_eq!(current.indexes,self.indexes);for row in &self.rows{assert!(current.rows.contains(row),"original row/raw/rowid changed in {}",self.table);}}
}
pub(crate) struct WaitProof {pub(crate) reached:Arc<AtomicUsize>,done:mpsc::Receiver<Duration>}
impl WaitProof {pub(crate) fn finish(self){assert_eq!(self.reached.load(Ordering::SeqCst),1,"target SQL hook not reached exactly once");assert!(self.done.recv_timeout(Duration::from_secs(5)).unwrap()>=Duration::from_millis(120));}}
pub(crate) fn delayed(images:Vec<Image>)->(WaitProof,Box<dyn FnOnce(&Path)>){
    delayed_with(images,Box::new(|_|{}))
}
pub(crate) fn delayed_with(images:Vec<Image>,change:Box<dyn FnOnce(&Connection)+Send>)->(WaitProof,Box<dyn FnOnce(&Path)>){
    let reached=Arc::new(AtomicUsize::new(0));let signal=reached.clone();let(done,wait)=mpsc::channel();
    let hook=Box::new(move|path:&Path|{
        assert_eq!(signal.fetch_add(1,Ordering::SeqCst),0);let db=Connection::open(path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();let started=Instant::now();
        std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));for image in images{image.install(&db);}change(&db);db.execute_batch("COMMIT").unwrap();done.send(started.elapsed()).unwrap();});
    });(WaitProof{reached,done:wait},hook)
}
pub(crate) struct Reset;
impl Drop for Reset{fn drop(&mut self){crate::receipts::helper_boundary::reset_test_hooks();crate::economic::guildsecret_helper_sql_observer::reset_busy();}}

// Separate from legacy delayed(): the GS definitions require actual SQLite busy.
pub(crate) struct BusyProof{reached:Arc<AtomicUsize>,busy:Arc<AtomicUsize>,locked:Arc<AtomicUsize>,done:mpsc::Receiver<Duration>}
impl BusyProof{pub(crate) fn finish(self){
    assert_eq!(self.reached.load(Ordering::SeqCst),1,"target original hook must be reached exactly once");
    self.done.recv_timeout(Duration::from_secs(5)).expect("actual busy holder did not finish");
    assert_eq!(self.busy.load(Ordering::SeqCst),1,"holder must be released by actual final Connection busy");
    assert_eq!(self.locked.load(Ordering::SeqCst),1,"the same final Connection must acquire its original transaction");
}}
pub(crate) fn busy_delayed(images:Vec<Image>)->(BusyProof,Box<dyn FnOnce(&Path)>){busy_delayed_with(images,Box::new(|_|{}))}
pub(crate) fn busy_delayed_with(images:Vec<Image>,change:Box<dyn FnOnce(&Connection)+Send>)->(BusyProof,Box<dyn FnOnce(&Path)>){busy_wait(images,change,false)}
pub(crate) fn busy_rollback(change:Box<dyn FnOnce(&Connection)+Send>)->(BusyProof,Box<dyn FnOnce(&Path)>){busy_wait(Vec::new(),change,true)}
fn busy_wait(images:Vec<Image>,change:Box<dyn FnOnce(&Connection)+Send>,rollback:bool)->(BusyProof,Box<dyn FnOnce(&Path)>){
    let reached=Arc::new(AtomicUsize::new(0));let original=reached.clone();
    let busy=Arc::new(AtomicUsize::new(0));let saw_busy=busy.clone();let locked=Arc::new(AtomicUsize::new(0));let saw_locked=locked.clone();let(done,wait)=mpsc::channel();
    let hook=Box::new(move|path:&Path|{
        assert_eq!(original.fetch_add(1,Ordering::SeqCst),0);let target=path.to_path_buf();let holder_path=target.clone();
        crate::economic::guildsecret_helper_sql_observer::arm_busy(target,Box::new(move|production|{
            assert!(production.is_autocommit());
            let holder=Connection::open_with_flags(&holder_path,OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
            holder.execute_batch("BEGIN EXCLUSIVE").unwrap();let started=Instant::now();
            let(release,held)=mpsc::channel();let(committed,joined)=mpsc::channel();
            std::thread::spawn(move||{
                if held.recv_timeout(Duration::from_secs(5)).is_err(){return;}
                for image in images{image.install(&holder);}change(&holder);
                holder.execute_batch(if rollback{"ROLLBACK"}else{"COMMIT"}).unwrap();
                committed.send(()).unwrap();done.send(started.elapsed()).unwrap();
            });
            Box::new(move|remaining|{assert_eq!(saw_busy.fetch_add(1,Ordering::SeqCst),0);release.send(()).unwrap();joined.recv_timeout(remaining).expect("holder must finish within the original SQL busy budget");})
        }),Box::new(move|production|{assert!(!production.is_autocommit());assert_eq!(saw_locked.fetch_add(1,Ordering::SeqCst),0);}));
    });
    (BusyProof{reached,busy,locked,done:wait},hook)
}
