//! Read-only original Python daily_wins attribution. Never clear or advance old records.
use super::*;
use rusqlite::{Connection,OpenFlags,TransactionBehavior};

pub(super) type Wins235=BTreeMap<(u32,String,i64),(u32,bool)>;
fn sidecars(path:&Path)->Result<()> {
    for suffix in ["-wal","-shm","-journal"] {
        let mut name=path.as_os_str().to_owned();name.push(suffix);
        checked(source_files::absent(Path::new(&name)))?;
    }Ok(())
}
pub(super) fn recheck(path:&Path,file:Option<&SourceFile>)->Result<()> {
    sidecars(path)?;checked(source_files::recheck_file(path,file))?;sidecars(path)
}
pub(super) fn capture(path:&Path)->Result<(Option<SourceFile>,Wins235)> {
    sidecars(path)?;
    let file=checked(SourceFile::capture(path,64*1024*1024))?;
    if file.is_none() {recheck(path,None)?;return Ok((None,BTreeMap::new()));}
    let mut db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|bad())?;
    db.busy_timeout(std::time::Duration::from_secs(5)).map_err(|_|bad())?;
    let read=db.transaction_with_behavior(TransactionBehavior::Deferred).map_err(|_|bad())?;
    let mut query=read.prepare("SELECT name,type,sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' AND type IN ('table','view','trigger')").map_err(|_|bad())?;
    let objects=query.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?)))
        .map_err(|_|bad())?.collect::<std::result::Result<Vec<_>,_>>().map_err(|_|bad())?;
    let normalize=|sql:&str|sql.split_whitespace().collect::<String>().to_ascii_uppercase().replace("IFNOTEXISTS","");
    let expected="CREATE TABLE daily_wins (rid INTEGER NOT NULL, server TEXT NOT NULL, day INTEGER NOT NULL, wins INTEGER NOT NULL, pending INTEGER NOT NULL, PRIMARY KEY (rid, server, day))";
    if objects.len()!=1||objects[0].0!="daily_wins"||objects[0].1!="table"||normalize(&objects[0].2)!=normalize(expected) {return Err(bad());}
    let mut index=read.prepare("PRAGMA index_list(daily_wins)").map_err(|_|bad())?;
    let indexes=index.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?)))
        .map_err(|_|bad())?.collect::<std::result::Result<Vec<_>,_>>().map_err(|_|bad())?;
    if indexes!=[("sqlite_autoindex_daily_wins_1".into(),true,"pk".into(),false)] {return Err(bad());}
    let mut rows=read.prepare("SELECT rid,server,day,wins,pending FROM daily_wins ORDER BY rid,server,day").map_err(|_|bad())?;
    let mut cursor=rows.query([]).map_err(|_|bad())?;let mut values=BTreeMap::new();
    while let Some(row)=cursor.next().map_err(|_|bad())? {
        if values.len()>=100000 {return Err(bad());}
        let rid:u32=row.get(0).map_err(|_|bad())?;let server:String=row.get(1).map_err(|_|bad())?;
        let day:i64=row.get(2).map_err(|_|bad())?;let wins:u32=row.get(3).map_err(|_|bad())?;let pending:u8=row.get(4).map_err(|_|bad())?;
        if rid==0||!crate::login::directory::valid_server_id(&server)||day<0||pending>1
            ||values.insert((rid,server,day),(wins,pending==1)).is_some() {return Err(bad());}
    }
    drop(cursor);drop(rows);drop(index);drop(query);
    recheck(path,file.as_ref())?;read.rollback().map_err(|_|bad())?;
    recheck(path,file.as_ref())?;Ok((file,values))
}
