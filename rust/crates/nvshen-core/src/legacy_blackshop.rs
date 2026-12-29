//! Shared caretaker lock plus the original Python blackshop byte-range lock.
//! Existing receipts stay byte-for-byte intact; native attempts use their DB table.
use super::*;
use crate::settings::{recruit::LegacyCustody,blackshop::{Original,PythonReceipt}};
pub(crate) struct BlackshopGuard {guard:Guard,custody:LegacyCustody,receipt:PythonReceipt}
impl BlackshopGuard {
 pub(crate) fn capture(original:&Original,identity:&str,rid:u32,server:&str)->Result<Self,String> {
  let folder=original.source().ok_or("黑市原来源变化")?;
  crate::accounts::no_redirect(folder).map_err(|_|"黑市原来源变化")?;
  let path=folder.join("unattended.lock");crate::accounts::no_redirect(&path).map_err(|_|"黑市原托管锁变化")?;
  let file=OpenOptions::new().read(true).write(true).create(!original.is_local_workspace()).truncate(false).open(&path).map_err(|_|"黑市原托管锁不可用")?;
  FileExt::try_lock_shared(&file).map_err(|_|"旧版托管占用原来源")?;let custody=LegacyCustody::capture(folder,&file)?;
  original.check_workspace_owner(&custody)?;
  let state=folder.join("unattended.json");let before=stamp(&state)?;let projection=read(&state,identity)?;
  if stamp(&state)?!=before{return Err("黑市原托管记录变化".into());}
  let receipt=PythonReceipt::capture(folder,rid,server)?;
  let result=Self {guard:Guard {_file:file,folder:folder.into(),identity:identity.into(),projection,stamp:before},custody,receipt};
  result.current(identity)?;original.check_workspace_owner(&result.custody)?;Ok(result)
 }
 pub(crate) fn pending_for(&self,owner:&crate::transport::blackshop_native::BlackshopOwner)->Result<bool,String>{self.receipt.pending_for(owner)}
 pub(crate) fn reply(&self,owner:&crate::transport::blackshop_native::BlackshopOwner,packet:&crate::transport::Packet)->Result<(),String>{self.receipt.reply(owner,packet)}
 pub(crate) fn publish(&self,owner:&crate::transport::blackshop_native::BlackshopOwner)->Result<(),String>{self.receipt.publish(owner)}
 pub(crate) fn clear(&self,terminal:&crate::economic::blackshop::BlackshopTerminal)->Result<(),String>{self.receipt.clear(terminal)}
 pub(crate) fn blocked(&self)->bool {self.receipt.blocked()}
 pub(crate) fn original(&self,identity:&str)->Result<(),String> {self.custody.original()?;if self.guard.identity!=identity{return Err("外来黑市原锁".into());}Ok(())}
 pub(crate) fn current(&self,identity:&str)->Result<(),String> {
  self.original(identity)?;self.custody.current()?;self.receipt.current()?;
  if self.guard.stamp!=stamp(&self.guard.folder.join("unattended.json"))?{return Err("黑市原托管记录变化".into());}
  if let Some(value)=&self.guard.projection{check(value,identity,"blackshop")?;}
  self.custody.current()?;self.receipt.current()
 }
 pub(crate) fn evidence(&self)->Result<Value,String> {self.original(&self.guard.identity)?;self.receipt.evidence()}
}
