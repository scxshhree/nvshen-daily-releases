//! Transfer retains the original journal ciphertext chain and pending document.
use super::*;
use base64::{engine::general_purpose::STANDARD,Engine as _};
use crate::migration_lineage::Capture;

#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Portable{schema:u8,base_plain:Option<String>,current_document:String,revision:Option<String>}
impl Drop for Portable{fn drop(&mut self){use zeroize::Zeroize;if let Some(v)=&mut self.base_plain{v.zeroize();}self.current_document.zeroize();}}

/// Parent holds the whole app quiescent and copies the journal/anchor bytes intact.
pub(crate) fn capture(store:&Store,lineage:&mut Capture)->Result<Zeroizing<Vec<u8>>>{
    crate::migration_lineage::with_runtime(&store.path,||capture_inner(store,lineage))
}
fn capture_inner(store:&Store,lineage:&mut Capture)->Result<Zeroizing<Vec<u8>>>{
    let loaded=journal::load(store)?;loaded.document.checked()?;
    let original=store.read()?;
    let base_plain=original.as_ref().map(|raw|{
        let text=std::str::from_utf8(raw).map_err(|_|error())?;
        crate::migration_lineage::historical_unprotect(text).map(|plain|STANDARD.encode(plain.as_slice())).map_err(|_|error())
    }).transpose()?;
    lineage.runtime_base(original.as_deref().map(Vec::as_slice))?;
    let db_path=store.path.with_file_name("caretaker-events.sqlite3");
    let anchor_path=store.path.with_file_name("caretaker-journal.protected");
    for path in [&db_path,&anchor_path]{no_redirect(path).map_err(|_|error())?;}
    if db_path.exists(){
        let mut db=rusqlite::Connection::open_with_flags(&db_path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|error())?;
        let tx=db.transaction().map_err(|_|error())?;
        let head:String=tx.query_row("SELECT protected FROM caretaker_head WHERE singleton=1",[],|row|row.get(0)).map_err(|_|error())?;
        lineage.runtime_cipher(&head)?;
        let plain=crate::migration_lineage::historical_unprotect(&head).map_err(|_|error())?;
        let head_value:Value=serde_json::from_slice(&plain).map_err(|_|error())?;
        let source=&head_value["identity"]["source"];
        if !source.is_null()&&source.as_str().is_none(){return Err(error());}
        lineage.runtime_origin_source(source.as_str())?;
        let mut statement=tx.prepare("SELECT protected FROM caretaker_events ORDER BY sequence").map_err(|_|error())?;
        let mut rows=statement.query([]).map_err(|_|error())?;let mut count=0;
        while let Some(row)=rows.next().map_err(|_|error())?{count+=1;if count>100000{return Err(error());}let cipher:String=row.get(0).map_err(|_|error())?;lineage.runtime_cipher(&cipher)?;}
        drop(rows);drop(statement);tx.commit().map_err(|_|error())?;
    }
    if anchor_path.exists(){let raw=read_bound(&anchor_path,65536)?;lineage.runtime_cipher(std::str::from_utf8(&raw).map_err(|_|error())?)?;}
    let current=journal::load(store)?;
    if current.revision!=loaded.revision||serde_json::to_vec(&current.document).map_err(|_|error())?!=serde_json::to_vec(&loaded.document).map_err(|_|error())?||store.read()?.as_deref().map(Vec::as_slice)!=original.as_deref().map(Vec::as_slice){return Err("迁移期间托管日志已变化".into());}
    let portable=Portable{schema:1,base_plain,current_document:serde_json::to_string(&loaded.document).map_err(|_|error())?,revision:loaded.revision};
    Ok(Zeroizing::new(serde_json::to_vec(&portable).map_err(|_|error())?))
}
fn read_bound(path:&std::path::Path,limit:u64)->Result<Zeroizing<Vec<u8>>>{no_redirect(path).map_err(|_|error())?;let file=File::open(path).map_err(|_|error())?;if !file.metadata().map_err(|_|error())?.is_file(){return Err(error());}let mut raw=Zeroizing::new(Vec::new());file.take(limit+1).read_to_end(&mut raw).map_err(|_|error())?;if raw.len()as u64>limit{return Err(error());}Ok(raw)}
/// Reprotect only the immutable base Document. Old journal/anchor stay exact bytes.
/// Returns the new base ciphertext for migration_lineage::install's private binding.
pub(crate) fn install_base(path:&std::path::Path,portable:&[u8])->Result<Option<Zeroizing<Vec<u8>>>>{
    if portable.len()>16*1024*1024||path.file_name().and_then(|n|n.to_str())!=Some("caretaker.protected"){return Err(error());}
    let value:Portable=serde_json::from_slice(portable).map_err(|_|error())?;
    if value.schema!=1{return Err(error());}let current:Document=serde_json::from_str(&value.current_document).map_err(|_|error())?;current.checked()?;
    no_redirect(path).map_err(|_|error())?;
    let Some(base)=&value.base_plain else{if path.exists(){return Err(error());}return Ok(None);};
    let plain=Zeroizing::new(STANDARD.decode(base).map_err(|_|error())?);if plain.len()>MAX_BYTES||STANDARD.encode(plain.as_slice())!=*base{return Err(error());}
    let original:Document=serde_json::from_slice(&plain).map_err(|_|error())?;original.checked()?;
    let protected=Zeroizing::new(crate::credentials::protect(&plain).map_err(|_|error())?.into_bytes());
    let mut file=OpenOptions::new().write(true).create_new(true).open(path).map_err(|_|error())?;use std::io::Write;file.write_all(&protected).and_then(|_|file.sync_all()).map_err(|_|error())?;
    Ok(Some(protected))
}
/// Run after unchanged journal/anchor copy and private lineage installation.
pub(crate) fn verify_installed(store:&Store,portable:&[u8])->Result<()>{
    let value:Portable=serde_json::from_slice(portable).map_err(|_|error())?;if value.schema!=1{return Err(error());}
    let loaded=journal::load(store)?;
    if serde_json::to_string(&loaded.document).map_err(|_|error())?!=value.current_document{return Err("迁移后的托管预约或历史状态不一致".into());}
    // Journal revision is unchanged because no original ciphertext/hash was rewritten.
    if store.path.with_file_name("caretaker-events.sqlite3").exists()&&loaded.revision!=value.revision{return Err(error());}Ok(())
}

#[cfg(all(test,windows))]
#[path="runtime_migration_transfer_tests.rs"]
mod tests;
