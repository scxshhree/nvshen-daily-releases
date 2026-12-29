//! Read-only old war receipt compatibility; new writes use the native diamond journal.
use super::*;

// Full mixed task never attributes an old unscoped unknown to a guessed role.
fn guildbox_whole_pending_in(db:&Connection,identity:&str,rid:u32,server:&str,live:Option<&str>)->Result<bool,String> {
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='guildwar_box_receipts')",[],|r|r.get(0)).map_err(|_|error())?;
    if !exists {return Ok(false);}
    let mut statement=db.prepare("SELECT id,identity,state,target_json FROM guildwar_box_receipts ORDER BY rowid").map_err(|_|error())?;
    let mut rows=statement.query([]).map_err(|_|error())?;let mut count=0usize;let mut pending=false;
    while let Some(row)=rows.next().map_err(|_|error())? {
        count+=1;if count>100000 {return Err(error());}
        let id:String=row.get(0).map_err(|_|error())?;let owner:String=row.get(1).map_err(|_|error())?;
        let state:String=row.get(2).map_err(|_|error())?;let raw:String=row.get(3).map_err(|_|error())?;
        if raw.len()>16*1024*1024||!identity_valid(&owner)||id.is_empty()||!["reserved","attempted","confirmed","not_sent"].contains(&state.as_str()) {return Err(error());}
        let value:Value=serde_json::from_str(&raw).map_err(|_|error())?;proof(&value)?;
        if !["reserved","attempted"].contains(&state.as_str())||live==Some(id.as_str()) {continue;}
        let binding=&value["original"]["originalSettings"]["role"];
        let scoped=match binding.as_array() {
            None if binding.is_null()=>None,
            Some(pair)if pair.len()==2&&pair[0].as_u64().is_some_and(|n|n>0&&n<=u64::from(u32::MAX))
                &&pair[1].as_str().is_some_and(|s|!s.trim().is_empty())=>Some((pair[0].as_u64().unwrap()as u32,pair[1].as_str().unwrap())),
            _=>return Err(error()),
        };
        if owner==identity||scoped.is_none()||scoped==Some((rid,server)) {pending=true;}
    }
    Ok(pending)
}
impl Journal {
    pub(crate) fn guildbox_whole_pending(&self,identity:&str,rid:u32,server:&str)->Result<bool,String> {
        if !identity_valid(identity)||rid==0||server.trim().is_empty() {return Err(error());}
        crate::accounts::no_redirect(&self.path).map_err(|_|error())?;
        if !self.path.try_exists().map_err(|_|error())? {return Ok(false);}
        let db=Connection::open_with_flags(&self.path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|error())?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|error())?;
        guildbox_whole_pending_in(&db,identity,rid,server,None)
    }
}
