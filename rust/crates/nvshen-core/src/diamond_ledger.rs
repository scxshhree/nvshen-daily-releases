//! Read-only view of the original gross diamond ledger. No Gate/schema factory.
use crate::{accounts::Summary, spending::{identity, server_day, CATEGORIES}};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use serde::{Deserialize,Serialize};
use std::{collections::{BTreeMap,BTreeSet},fs::{File,OpenOptions},io::Read,path::{Path,PathBuf},time::Duration};
type Result<T>=std::result::Result<T,String>;
fn unavailable()->String{"钻石账本不可用，原记录未修改".into()}
const MAX_ROWS:usize=100_000;
const DETAIL_ROWS:usize=200;
#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub struct Alias{pub id:String,pub account:String,pub channel:String}
#[derive(Clone,Debug,Default,Serialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub struct Totals{pub spent:i64,pub confirmed_spent:i64,pub accounted:i64,pub income:i64,pub pending:i64,pub pending_count:u32,pub reserved_today:i64}
#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub struct Entry{pub id:String,pub alias:Option<Alias>,pub day:i64,pub category:String,pub reserved:i64,pub spent:Option<i64>,pub income:i64,pub state:String,pub created:i64,pub updated:i64}
#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub struct RoleLedger{pub rid:u32,pub server_id:String,pub name:String,pub aliases:Vec<Alias>,pub totals:Totals,pub categories:BTreeMap<String,Totals>,pub entries:Vec<Entry>,pub details_truncated:bool}
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct Snapshot{pub day:i64,pub observed_at:i64,pub available:bool,pub initialized:bool,pub rows:Vec<RoleLedger>}
#[derive(Clone,Debug,Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct HistoryQuery {
    pub rid:u32,pub server_id:String,pub from_day:Option<i64>,pub to_day:Option<i64>,
    pub state:Option<String>,pub category:Option<String>,pub offset:u32,pub limit:u32,
}
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct HistoryPage {
    pub rid:u32,pub server_id:String,pub available:bool,pub initialized:bool,
    pub offset:u32,pub limit:u32,pub total:u64,pub entries:Vec<Entry>,
}
const ENTRY_FIELDS:&str="id,identity,day,category,reserved,spent,income,state,created,updated";
const STATES:[&str;4]=["pending","confirmed","accounted","cancelled"];
const UNVERIFIED_FILTER:&str="unverified";
const DAYS:std::ops::RangeInclusive<i64>=18518..=47482;

#[cfg(windows)]
fn file_id(file:&File)->Result<(u64,u64)>{
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle,BY_HANDLE_FILE_INFORMATION};
    let mut info=BY_HANDLE_FILE_INFORMATION::default();
    if unsafe{GetFileInformationByHandle(file.as_raw_handle(),&mut info)}==0{return Err(unavailable());}
    Ok((u64::from(info.dwVolumeSerialNumber),(u64::from(info.nFileIndexHigh)<<32)|u64::from(info.nFileIndexLow)))
}
#[cfg(unix)]
fn file_id(file:&File)->Result<(u64,u64)>{use std::os::unix::fs::MetadataExt;let m=file.metadata().map_err(|_|unavailable())?;Ok((m.dev(),m.ino()))}
#[cfg(not(any(windows,unix)))]
fn file_id(_: &File)->Result<(u64,u64)>{Err(unavailable())}
fn directory(path:&Path)->Result<File>{
    crate::accounts::no_redirect(path).map_err(|_|unavailable())?;
    let mut open=OpenOptions::new();open.read(true);
    #[cfg(windows)]{use std::os::windows::fs::OpenOptionsExt;open.custom_flags(0x02000000).share_mode(3);}
    let file=open.open(path).map_err(|_|unavailable())?;
    if !file.metadata().map_err(|_|unavailable())?.is_dir(){return Err(unavailable());}Ok(file)
}
struct Custody{path:PathBuf,parent:File,leaf:File,parent_id:(u64,u64),leaf_id:(u64,u64)}
fn stable_file(path:&Path)->Result<File>{
    let mut open=OpenOptions::new();open.read(true);
    // Prevent header changes/deletion while SQLite opens its independent read
    // handle. Existing writers make this short read fail rather than mutate.
    #[cfg(windows)]{use std::os::windows::fs::OpenOptionsExt;open.share_mode(1);}
    open.open(path).map_err(|_|unavailable())
}
impl Custody{
    fn capture(path:&Path)->Result<Self>{let parent=directory(path.parent().ok_or_else(unavailable)?)?;let leaf=stable_file(path)?;
        if !leaf.metadata().map_err(|_|unavailable())?.is_file(){return Err(unavailable());}
        let value=Self{path:path.into(),parent_id:file_id(&parent)?,leaf_id:file_id(&leaf)?,parent,leaf};value.current()?;Ok(value)}
    fn current(&self)->Result<()>{crate::accounts::no_redirect(&self.path).map_err(|_|unavailable())?;let parent=directory(self.path.parent().ok_or_else(unavailable)?)?;let leaf=File::open(&self.path).map_err(|_|unavailable())?;
        if file_id(&parent)?!=self.parent_id||file_id(&self.parent)?!=self.parent_id||file_id(&leaf)?!=self.leaf_id||file_id(&self.leaf)?!=self.leaf_id{return Err(unavailable());}
        for suffix in ["-wal","-shm","-journal"]{let mut name=self.path.as_os_str().to_owned();name.push(suffix);crate::accounts::no_redirect(Path::new(&name)).map_err(|_|unavailable())?;}Ok(())}
}
fn groups(accounts:&[Summary])->Result<(Vec<RoleLedger>,BTreeMap<String,(usize,Alias)>)>{
    let mut rows:Vec<RoleLedger>=Vec::new();let mut roles=BTreeMap::new();let mut identities=BTreeMap::new();
    for account in accounts{let Some(role)=&account.primary_role else{continue;};let digest=identity(&account.account,account.channel.id(),role.rid,&role.server_id).map_err(|_|unavailable())?;
        let index=*roles.entry((role.rid,role.server_id.clone())).or_insert_with(||{let i=rows.len();rows.push(RoleLedger{rid:role.rid,server_id:role.server_id.clone(),name:role.name.clone(),aliases:Vec::new(),totals:Totals::default(),categories:CATEGORIES.iter().map(|key|((*key).into(),Totals::default())).collect(),entries:Vec::new(),details_truncated:false});i});
        let alias=Alias{id:account.id.clone(),account:account.account.clone(),channel:account.channel.id().into()};
        if let Some((prior,_))=identities.get(&digest){if *prior!=index{return Err(unavailable());}continue;}
        rows[index].aliases.push(alias.clone());identities.insert(digest,(index,alias));
    }Ok((rows,identities))
}
fn role_key(row: &RoleLedger) -> Result<String> {
    crate::legacy_giftcode::role_digest(row.rid, &row.server_id).map_err(|_| unavailable())
}
fn visible_bindings(db: &Connection, rows: &[RoleLedger], identities: &BTreeMap<String, (usize, Alias)>) -> Result<BTreeMap<String, usize>> {
    if rows.is_empty() {
        return Ok(BTreeMap::new());
    }
    let roles = rows.iter().enumerate().map(|(i, row)| Ok((role_key(row)?, i))).collect::<Result<BTreeMap<_, _>>>()?;
    let mut visible = BTreeMap::new();
    for (id, identity, role) in crate::spending::entry_roles::ledger_bindings(db, MAX_ROWS).map_err(|_| unavailable())? {
        let bound = roles.get(&role).copied();
        if identities.get(&identity).is_some_and(|(known, _)| bound != Some(*known)) {
            return Err(unavailable());
        }
        if let Some(index) = bound {
            visible.insert(id, index);
        }
    }
    Ok(visible)
}
fn add(value:&mut i64,amount:i64)->Result<()>{*value=value.checked_add(amount).ok_or_else(unavailable)?;Ok(())}
fn total(value:&mut Totals,entry:&Entry,day:i64)->Result<()>{
    if entry.state=="pending"{add(&mut value.pending,entry.reserved)?;value.pending_count=value.pending_count.checked_add(1).ok_or_else(unavailable)?;}
    if entry.day==day{
        if entry.state!="cancelled"{add(&mut value.reserved_today,entry.reserved)?;}
        if matches!(entry.state.as_str(),"confirmed"|"accounted"){add(&mut value.spent,entry.spent.ok_or_else(unavailable)?)?;}
        if entry.state=="accounted"{add(&mut value.accounted,entry.spent.ok_or_else(unavailable)?)?;}
        if entry.state=="confirmed"{add(&mut value.confirmed_spent,entry.spent.ok_or_else(unavailable)?)?;add(&mut value.income,entry.income)?;}
    }Ok(())
}
fn schema(db:&Connection)->Result<bool>{
    table_schema(db,"entries","PRAGMA table_info(entries)",&[("id","TEXT",0,1),("identity","TEXT",1,0),("day","INTEGER",1,0),("category","TEXT",1,0),("reserved","INTEGER",1,0),("spent","INTEGER",0,0),("income","INTEGER",1,0),("state","TEXT",1,0),("created","INTEGER",1,0),("updated","INTEGER",1,0)])
}
pub(crate) fn has_pending_entries(db: &Connection) -> Result<bool> {
    if !schema(db)? {
        return Ok(false);
    }
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM entries WHERE state='pending')",
        [],
        |row| row.get(0),
    )
    .map_err(|_| unavailable())
}
fn table_schema(db:&Connection,name:&str,pragma:&str,expected:&[(&str,&str,i64,i64)])->Result<bool>{
    let kind:Option<String>=db.query_row("SELECT type FROM sqlite_master WHERE name=?",[name],|r|r.get(0)).optional().map_err(|_|unavailable())?;
    let Some(kind)=kind else{return Ok(false);};if kind!="table"{return Err(unavailable());}
    let mut statement=db.prepare(pragma).map_err(|_|unavailable())?;
    let actual=statement.query_map([],|r|Ok((r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(5)?))).map_err(|_|unavailable())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|unavailable())?;
    if actual!=expected.iter().map(|&(n,t,a,b)|(n.into(),t.into(),a,b)).collect::<Vec<_>>(){return Err("钻石账本表结构与原账本不匹配，原文件未修改".into());}Ok(true)
}
use rusqlite::OptionalExtension;
/// Caller supplies saved account-library rows and the original local-clock date.
/// No arbitrary identity hash, pending resolution or schema mutation is accepted.
pub fn read(path:&Path,accounts:&[Summary],at:i64)->Result<Snapshot>{read_checked(path,accounts,at,||Ok(()))}
#[cfg(windows)]
pub(crate) fn validate_original(path: &Path) -> Result<()> {
    with_ledger(path, |db| {
        if schema(db)? {
            read_entries(db, 0, &BTreeMap::new(), &mut [])?;
        }
        Ok(())
    })?;
    Ok(())
}

fn read_checked(path:&Path,accounts:&[Summary],at:i64,after_rows:impl FnOnce()->Result<()>)->Result<Snapshot>{
    let day=server_day(at).map_err(|e|e.to_string())?;let(mut rows,identities)=groups(accounts)?;
    let initialized=with_ledger(path,|tx|{let initialized=schema(tx)?;if initialized {read_entries(tx,day,&identities,&mut rows)?;} after_rows()?;Ok(initialized)})?;
    Ok(Snapshot{day,observed_at:at,available:initialized.is_some(),initialized:initialized.unwrap_or(false),rows})
}
fn with_ledger<T>(path:&Path,read:impl FnOnce(&Connection)->Result<T>)->Result<Option<T>>{
    if !path.is_absolute()||path.file_name().and_then(|n|n.to_str())!=Some("diamond_spending.sqlite3"){return Err(unavailable());}
    crate::accounts::no_redirect(path).map_err(|_|unavailable())?;
    if !path.try_exists().map_err(|_|unavailable())?{return Ok(None);}
    let custody=Custody::capture(path)?;
    // The original BudgetGate uses rollback journals. WAL read connections may
    // alter shared-memory read marks even with READ_ONLY, so decline that format.
    let mut header=[0u8;20];File::open(path).map_err(|_|unavailable())?.read_exact(&mut header).map_err(|_|unavailable())?;
    if &header[..16]!=b"SQLite format 3\0"{return Err(unavailable());}
    if header[18]!=1||header[19]!=1{return Err("钻石账本正在使用 WAL 格式，暂未读取，原文件未修改".into());}
    let mut db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY|OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|_|unavailable())?;
    db.busy_timeout(Duration::from_secs(5)).map_err(|_|unavailable())?;db.execute_batch("PRAGMA query_only=ON").map_err(|_|unavailable())?;
    custody.current()?;let tx=db.transaction_with_behavior(TransactionBehavior::Deferred).map_err(|_|unavailable())?;
    let output=read(&tx)?;custody.current()?;tx.commit().map_err(|_|unavailable())?;custody.current()?;
    Ok(Some(output))
}
fn read_entries(tx:&Connection,day:i64,identities:&BTreeMap<String,(usize,Alias)>,rows:&mut[RoleLedger])->Result<()>{
        let bindings=visible_bindings(tx,rows,identities)?;
        let mut statement=tx.prepare(&format!("SELECT {ENTRY_FIELDS} FROM entries ORDER BY created DESC,id DESC")).map_err(|_|unavailable())?;
        let mut query=statement.query([]).map_err(|_|unavailable())?;let mut count=0;let mut seen=BTreeSet::new();
        while let Some(row)=query.next().map_err(|_|unavailable())?{count+=1;if count>MAX_ROWS{return Err("钻石账本记录超出读取上限，原文件未修改".into());}
            let (digest,mut entry)=original_entry(row)?;
            if !seen.insert(entry.id.clone()){return Err(unavailable());}
            let index=if let Some((index,alias))=identities.get(&digest){entry.alias=Some(alias.clone());*index}
                else if let Some(index)=bindings.get(&entry.id){*index}else{continue;};
            let role=&mut rows[index];
            total(&mut role.totals,&entry,day)?;total(role.categories.get_mut(&entry.category).ok_or_else(unavailable)?,&entry,day)?;
            if entry.day==day||matches!(entry.state.as_str(),"pending"|"accounted"){if role.entries.len()<DETAIL_ROWS{role.entries.push(entry);}else{role.details_truncated=true;}}
        }
    Ok(())
}
fn original_entry(row:&rusqlite::Row<'_>)->Result<(String,Entry)>{
    let digest:String=row.get(1).map_err(|_|unavailable())?;
    let entry=Entry{id:row.get(0).map_err(|_|unavailable())?,alias:None,
        day:row.get(2).map_err(|_|unavailable())?,category:row.get(3).map_err(|_|unavailable())?,reserved:row.get(4).map_err(|_|unavailable())?,
        spent:row.get(5).map_err(|_|unavailable())?,income:row.get(6).map_err(|_|unavailable())?,state:row.get(7).map_err(|_|unavailable())?,
        created:row.get(8).map_err(|_|unavailable())?,updated:row.get(9).map_err(|_|unavailable())?};
    if !CATEGORIES.contains(&entry.category.as_str()){return Err("钻石账本包含未支持分类，未汇总，原记录未修改".into());}
    if entry.id.is_empty()||entry.id.len()>256||digest.len()!=64||!digest.bytes().all(|c|c.is_ascii_hexdigit()&&!c.is_ascii_uppercase())
        ||!DAYS.contains(&entry.day)||entry.reserved<0||entry.income<0||entry.spent.is_some_and(|n|n<0)||entry.created<=0
        ||entry.updated<entry.created||!STATES.contains(&entry.state.as_str())
        ||matches!(entry.state.as_str(),"confirmed"|"accounted")&&entry.spent.is_none(){return Err(unavailable());}
    Ok((digest,entry))
}

pub fn history(path:Option<&Path>,accounts:&[Summary],query:&HistoryQuery)->Result<HistoryPage>{
    if query.rid==0||!crate::login::directory::valid_server_id(&query.server_id)
        ||!(1..=100).contains(&query.limit)||query.state.as_deref().is_some_and(|s|s!=UNVERIFIED_FILTER&&!STATES.contains(&s))
        ||query.category.as_deref().is_some_and(|s|!CATEGORIES.contains(&s))
        ||[query.from_day,query.to_day].into_iter().flatten().any(|day|!DAYS.contains(&day))
        ||matches!((query.from_day,query.to_day),(Some(from),Some(to)) if from>to){return Err("钻石历史的角色、筛选或分页参数无效".into());}
    let (roles,identities)=groups(accounts)?;
    let index=roles.iter().position(|r|r.rid==query.rid&&r.server_id==query.server_id).ok_or("当前保存账号中没有这个绑定角色")?;
    let owners: BTreeMap<_,_>=identities.iter().filter_map(|(digest,(i,alias))|(*i==index).then(|| (digest.clone(),alias.clone()))).collect();
    let mut page=HistoryPage{rid:query.rid,server_id:query.server_id.clone(),available:false,initialized:false,
        offset:query.offset,limit:query.limit,total:0,entries:vec![]};
    let Some(path)=path else{return Ok(page)};
    if owners.is_empty(){return Err(unavailable());}
    let found=with_ledger(path,|tx|{
        if !schema(tx)?{return Ok(false);}
        use rusqlite::{params_from_iter,types::Value as SqlValue};
        let bindings=visible_bindings(tx,&roles,&identities)?;
        let mut args:Vec<SqlValue>=owners.keys().cloned().map(SqlValue::Text).collect();
        let vars=vec!["?";args.len()].join(",");
        let mut clause=format!("identity COLLATE BINARY IN ({vars})");
        if bindings.values().any(|i|*i==index) {
            clause=format!("({clause} OR id COLLATE BINARY IN (SELECT entry_id FROM entry_role_bindings_v1 WHERE role_key COLLATE BINARY=?))");
            args.push(role_key(&roles[index])?.into());
        }
        let state=query.state.as_deref();
        if state==Some(UNVERIFIED_FILTER){
            clause.push_str(" AND state COLLATE BINARY IN ('pending','accounted')");
        }
        for (predicate,v) in [("day>=?",query.from_day.map(SqlValue::Integer)),("day<=?",query.to_day.map(SqlValue::Integer)),
            ("state COLLATE BINARY=?",state.filter(|s|*s!=UNVERIFIED_FILTER).map(|s|SqlValue::Text(s.into()))),("category COLLATE BINARY=?",query.category.clone().map(SqlValue::Text))]{
            if let Some(v)=v{clause.push_str(" AND ");clause.push_str(predicate);args.push(v);}
        }
        // Count and slice share the original read transaction, including an empty/out-of-range page.
        page.total=tx.query_row(&format!("SELECT count(*) FROM entries WHERE {clause}"),params_from_iter(&args),|r|r.get(0)).map_err(|_|unavailable())?;
        let mut stmt=tx.prepare(&format!("SELECT {ENTRY_FIELDS} FROM entries WHERE {clause} ORDER BY created DESC,id COLLATE BINARY DESC LIMIT ? OFFSET ?")).map_err(|_|unavailable())?;
        args.push(i64::from(query.limit).into());args.push(i64::from(query.offset).into());
        let mut rows=stmt.query(params_from_iter(&args)).map_err(|_|unavailable())?;
        while let Some(row)=rows.next().map_err(|_|unavailable())?{
            let (digest,mut entry)=original_entry(row)?;
            if let Some(alias)=owners.get(&digest){
                entry.alias=Some(alias.clone());
            }else if bindings.get(&entry.id)!=Some(&index){
                return Err(unavailable());
            }
            page.entries.push(entry);
        }
        Ok(true)
    })?;
    page.available=found.is_some();page.initialized=found.unwrap_or(false);
    Ok(page)
}
mod dispatch;
pub use dispatch::{dispatch_summary,DispatchSummary};
#[cfg(test)]#[path="diamond_ledger_tests.rs"]mod tests;
