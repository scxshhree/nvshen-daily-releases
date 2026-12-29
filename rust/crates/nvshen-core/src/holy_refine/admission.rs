//! Same original operation and saved role, retained through the sole socket actor.
use super::{receipts::Store,Result,bad};
use crate::{accounts::{AccountGuard,RewardRoleAliases,SendPermit},assets::SessionNonce,login::{gateway::Role,lease::dispatch_read_life::LeaseWitness},settings::account_source::Custody,transport::{Observer,Packet}};
use std::{sync::{Arc,Weak,Mutex,atomic::{AtomicBool,AtomicU64,Ordering}},collections::VecDeque};
use tokio_util::sync::CancellationToken;
pub(crate) struct Original{
 pub account:AccountGuard,pub aliases:RewardRoleAliases,pub settings:Option<Custody>,pub settings_store:crate::settings::Store,pub settings_revision:Option<String>,pub role:Role,pub account_name:String,pub channel:String,
 pub account_lease:LeaseWitness,pub role_lease:LeaseWitness,pub nonce:SessionNonce,pub observer:Observer,
 pub generation:Weak<AtomicU64>,pub operation_generation:u64,pub operation_live:Weak<AtomicBool>,pub cancel:CancellationToken,
 pub legacy:Vec<(String,crate::legacy_admission::PreflightGuard)>,
 pub budget_path:std::path::PathBuf,
}
type DebitRow=(String,i64,String,i64,Option<i64>,i64,String,i64,i64);
struct Held{original:Original,store:Option<Arc<Store>>,floor:AtomicU64,armed:Mutex<Option<(u16,Vec<u8>)>>,debit:Mutex<Option<(String,DebitRow)>>,wire:AtomicBool}
#[derive(Clone)]pub(crate) struct Admission(Arc<Held>);
pub(crate) struct SendLease{db:Option<rusqlite::Connection>}
impl Drop for SendLease{fn drop(&mut self){if let Some(db)=&self.db{let _=db.execute_batch("ROLLBACK");}}}
impl Admission{
 pub(crate) fn capture(original:Original,store:Option<Arc<Store>>)->Result<Self>{let value=Self(Arc::new(Held{original,store,floor:AtomicU64::new(0),armed:Mutex::new(None),debit:Mutex::new(None),wire:AtomicBool::new(false)}));value.current()?;Ok(value)}
 pub(crate) fn current(&self)->Result<()>{let o=&self.0.original;
  if o.cancel.is_cancelled()||!o.observer.is_connected()||o.generation.upgrade().is_none_or(|g|g.load(Ordering::SeqCst)!=o.operation_generation)||o.operation_live.upgrade().is_none_or(|l|!l.load(Ordering::SeqCst)){return Err("戰體洗練已停止或原连接已变化".into());}
  o.account.require_original(&o.account_name,&o.channel,&o.role).map_err(|e|e.to_string())?;o.account.recheck().map_err(|e|e.to_string())?;
  o.aliases.current()?;for(id,guard)in &o.legacy{guard.check_task(id,"goldtouch")?;}if let Some(settings)=&o.settings{settings.check_current()?;}else{o.settings_store.task_admission(o.settings_revision.as_deref())?;}o.account_lease.recheck()?;o.role_lease.recheck()?;if let Some(store)=&self.0.store{store.current()?;self.check_budget_aliases()?;}Ok(())
 }
 fn check_budget_aliases(&self)->Result<()>{let path=&self.0.original.budget_path;crate::accounts::no_redirect(path).map_err(|_|bad())?;if !path.exists(){return Ok(());}
  let db=rusqlite::Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|bad())?;
  self.check_budget_in(&db)
 }
 fn check_budget_in(&self,db:&rusqlite::Connection)->Result<()>{
  let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='entries')",[],|row|row.get(0)).map_err(|_|bad())?;if !present{return Ok(());}
  let own=self.0.debit.lock().map_err(|_|bad())?.clone();
  if let Some((id,expected))=&own{if Self::debit_row(&db,id)?!=*expected{return Err("原洗練扣款预约已变化，未发送".into());}}
  let own=own.map(|(id,_)|id);
  for id in self.0.original.aliases.identities()?{let count:i64=db.query_row("SELECT COUNT(*) FROM entries WHERE identity=? AND state='pending' AND (? IS NULL OR id<>?)",rusqlite::params![id,own,own],|row|row.get(0)).map_err(|_|bad())?;if count!=0{return Err("同角色保存账号有未确认的钻石扣款，未执行洗練".into());}}
  Ok(())
 }
 pub(crate) fn send_lease(&self)->Result<SendLease>{
  self.current()?;
  #[cfg(test)]BEFORE_SQL.with(|hook|{if let Some(hook)=hook.borrow_mut().take(){hook();}});
  let path=&self.0.original.budget_path;if !path.exists(){return Ok(SendLease{db:None});}
  crate::accounts::no_redirect(path).map_err(|_|bad())?;let db=rusqlite::Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|bad())?;
  db.busy_timeout(std::time::Duration::from_secs(5)).map_err(|_|bad())?;db.execute_batch("BEGIN IMMEDIATE").map_err(|_|bad())?;
  let lease=SendLease{db:Some(db)};self.check_budget_in(lease.db.as_ref().ok_or_else(bad)?)?;self.current()?;Ok(lease)
 }
 fn debit_row(db:&rusqlite::Connection,id:&str)->Result<DebitRow>{db.query_row("SELECT identity,day,category,reserved,spent,income,state,created,updated FROM entries WHERE id=?",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?,r.get(8)?))).map_err(|_|bad())}
 pub(crate) fn hold_debit(&self,id:Option<&str>)->Result<()>{let held=if let Some(id)=id{
  let db=rusqlite::Connection::open_with_flags(&self.0.original.budget_path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|bad())?;let row=Self::debit_row(&db,id)?;let o=&self.0.original;
  let selected=crate::spending::identity(&o.account_name,&o.channel,o.role.rid,&o.role.server_id).map_err(|_|bad())?;
  if row.0!=selected||row.2!="other"||row.3<=0||row.4.is_some()||row.5!=0||row.6!="pending"{return Err(bad());}Some((id.into(),row))
 }else{None};*self.0.debit.lock().map_err(|_|bad())?=held;Ok(())}
 pub(crate) fn debit_original(&self)->Result<()>{if let Some((id,row))=self.0.debit.lock().map_err(|_|bad())?.as_ref(){let db=rusqlite::Connection::open_with_flags(&self.0.original.budget_path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|bad())?;if Self::debit_row(&db,id)?!=*row{return Err("原洗練扣款行已变化，未覆盖收尾".into());}}Ok(())}
 pub(crate) fn check_actor_role(&self,nonce:SessionNonce,rid:u32,server:&str,name:&str)->Result<()>{self.current()?;let o=&self.0.original;if nonce!=o.nonce||rid!=o.role.rid||server!=o.role.server_id||name!=o.role.name{return Err(bad());}Ok(())}
 pub(crate) fn send_permit(&self)->Result<SendPermit>{self.current()?;self.0.original.account.send_permit().map_err(|e|e.to_string())}
 pub(crate) fn same(&self,other:&Self)->bool{Arc::ptr_eq(&self.0,&other.0)}
 pub(crate) fn observe(&self,sequence:u64)->Result<()>{self.current()?;let old=self.0.floor.load(Ordering::SeqCst);if sequence<=old{return Err(bad());}self.0.floor.store(sequence,Ordering::SeqCst);Ok(())}
 pub(crate) fn check_window(&self,cache:&VecDeque<Packet>,sequence:u64)->Result<()>{self.current()?;let floor=self.0.floor.load(Ordering::SeqCst);if floor==0||sequence<floor||cache.front().is_some_and(|p|p.sequence>floor+1)||cache.iter().any(|p|p.sequence>floor&&matches!(p.command,11088..=11099|10302|10305|10310)){return Err("戰體或资产原快照窗口已变化，未发送".into());}Ok(())}
 pub(crate) fn arm(&self,command:u16,body:Vec<u8>)->Result<()>{self.current()?;if !matches!(command,11090|11094)||self.0.store.is_none(){return Err(bad());}let mut slot=self.0.armed.lock().map_err(|_|bad())?;if slot.is_some(){return Err(bad());}self.0.wire.store(false,Ordering::SeqCst);*slot=Some((command,body));Ok(())}
 pub(crate) fn require(&self,command:u16,body:&[u8])->Result<()>{self.current()?;if self.0.armed.lock().map_err(|_|bad())?.as_ref().is_none_or(|(cmd,bytes)|*cmd!=command||bytes!=body){return Err(bad());}Ok(())}
 pub(crate) fn disarm(&self){if let Ok(mut slot)=self.0.armed.lock(){*slot=None;}}
 pub(crate) fn enter_wire(&self,command:u16,body:&[u8])->Result<()>{self.require(command,body)?;self.0.wire.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|bad())?;Ok(())}
 pub(crate) fn proven_not_sent(&self)->bool{!self.0.wire.load(Ordering::SeqCst)}
}
#[cfg(test)]thread_local!{static BEFORE_SQL:std::cell::RefCell<Option<Box<dyn FnOnce()>>>=const{std::cell::RefCell::new(None)};}
#[cfg(test)]pub(crate) fn before_sql(hook:Box<dyn FnOnce()>){BEFORE_SQL.with(|slot|assert!(slot.borrow_mut().replace(hook).is_none()));}
