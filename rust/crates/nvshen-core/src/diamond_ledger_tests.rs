use super::*;
use crate::{accounts::Binding, login::Channel};
use std::fs;

const NOW:i64=1_794_796_200;
const SQL:&str="CREATE TABLE entries (id TEXT PRIMARY KEY, identity TEXT NOT NULL, day INTEGER NOT NULL, category TEXT NOT NULL, reserved INTEGER NOT NULL, spent INTEGER, income INTEGER NOT NULL DEFAULT 0, state TEXT NOT NULL, created INTEGER NOT NULL, updated INTEGER NOT NULL)";
fn account(id:&str,channel:Channel,rid:u32,server:&str)->Summary{
    Summary{id:id.into(),account:format!("测试{id}"),channel,note:String::new(),enabled:false,primary_role:Some(Binding{rid,server_id:server.into(),name:format!("角色{rid}")}),has_password:true}
}
fn digest(account:&Summary)->String{let role=account.primary_role.as_ref().unwrap();identity(&account.account,account.channel.id(),role.rid,&role.server_id).unwrap()}
fn fixture(path:&Path)->Connection{let db=Connection::open(path).unwrap();db.execute_batch(SQL).unwrap();db}
fn row(db:&Connection,id:&str,who:&str,day:i64,category:&str,reserved:i64,spent:Option<i64>,income:i64,state:&str){
    db.execute("INSERT INTO entries VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)",rusqlite::params![id,who,day,category,reserved,spent,income,state,NOW]).unwrap();
}
fn bytes(folder:&Path)->BTreeMap<String,Vec<u8>>{fs::read_dir(folder).unwrap().map(|entry|{let entry=entry.unwrap();(entry.file_name().to_string_lossy().into_owned(),fs::read(entry.path()).unwrap())}).collect()}

fn history113_query()->HistoryQuery{HistoryQuery{rid:7,server_id:"ns_300".into(),from_day:None,to_day:None,
    state:None,category:None,offset:0,limit:100}}

#[test]
fn ledger113_history_counts_all_original_states_and_pages_aliases_without_crossing_roles(){
    let temp=tempfile::tempdir().unwrap();let path=temp.path().join("diamond_spending.sqlite3");
    let accounts=[account("a",Channel::Gjx,7,"ns_300"),account("b",Channel::H365,7,"ns_300"),
        account("c",Channel::Gjx,8,"ns_300"),account("d",Channel::Gjx,7,"ns_301")];
    let owners=accounts.iter().map(digest).collect::<Vec<_>>();let db=fixture(&path);let day=server_day(NOW).unwrap();
    for i in 0..205{
        row(&db,&format!("entry-{i:03}"),&owners[i%2],day-10,"quickbattle",30,Some(25),3,"confirmed");
    }
    row(&db,"a-earlier-id-recent-time",&owners[0],day-4,"dispatch",0,Some(0),12,"confirmed");
    db.execute("UPDATE entries SET created=?1,updated=?1 WHERE id='a-earlier-id-recent-time'",[NOW+1]).unwrap();
    row(&db,"void",&owners[1],day,"other",30,None,0,"cancelled");
    row(&db,"held",&owners[1],day-3,"other",55,None,0,"pending");
    row(&db,"legacy",&owners[0],day-2,"stargod",100,Some(100),0,"accounted");
    for (i,id) in [(2,"other-role"),(3,"different-server")]{row(&db,id,&owners[i],day-2,"stargod",99,Some(99),0,"accounted");}
    drop(db);
    let matrix=bytes(temp.path());let q=history113_query();
    let first=history(Some(&path),&accounts,&q).unwrap();
    assert!(first.available&&first.initialized);assert_eq!((first.total,first.entries.len()),(209,100));
    assert_eq!(first.entries[0].id,"a-earlier-id-recent-time");
    let mut all=first.entries;
    for offset in [100,200,300]{
        let page=history(Some(&path),&accounts,&HistoryQuery{offset,..q.clone()}).unwrap();
        assert_eq!(page.total,209);
        if offset==300{assert!(page.entries.is_empty());}
        all.extend(page.entries);
    }
    assert_eq!(all.iter().map(|v|&v.id).collect::<BTreeSet<_>>().len(),209);
    assert!(all.windows(2).all(|w|(w[0].created,&w[0].id)>(w[1].created,&w[1].id)));
    assert!(!all.iter().any(|e|e.id=="other-role"||e.id=="different-server"));
    let confirmed=history(Some(&path),&accounts,&HistoryQuery{state:Some("confirmed".into()),category:Some("quickbattle".into()),
        from_day:Some(day-10),to_day:Some(day-10),offset:200,..q.clone()}).unwrap();
    assert_eq!(confirmed.total,205);assert_eq!(confirmed.entries.iter().map(|e|e.id.as_str()).collect::<Vec<_>>(),
        ["entry-004","entry-003","entry-002","entry-001","entry-000"]);
    for e in &confirmed.entries{assert_eq!(e.alias.as_ref().unwrap().id,if e.id.ends_with('3')||e.id.ends_with('1'){"b"}else{"a"});}
    for (state,id,amount) in [("pending","held",None),("accounted","legacy",Some(100)),("cancelled","void",None)]{
        let page=history(Some(&path),&accounts,&HistoryQuery{state:Some(state.into()),from_day:Some(day-3),to_day:Some(day),..q.clone()}).unwrap();
        assert_eq!(page.total,1);let e=&page.entries[0];assert_eq!((&*e.id,&*e.state,e.spent),(id,state,amount));
    }
    let unverified=HistoryQuery{state:Some(UNVERIFIED_FILTER.into()),limit:1,..q.clone()};
    for (offset,id,state) in [(0,"legacy","accounted"),(1,"held","pending")]{
        let page=history(Some(&path),&accounts,&HistoryQuery{offset,..unverified.clone()}).unwrap();
        assert_eq!(page.total,2);
        assert_eq!((page.entries[0].id.as_str(),page.entries[0].state.as_str()),(id,state));
    }
    let paid_from_last_two_days=history(Some(&path),&accounts,&HistoryQuery{from_day:Some(day-2),category:Some("stargod".into()),..unverified}).unwrap();
    assert_eq!(paid_from_last_two_days.total,1);
    assert_eq!(paid_from_last_two_days.entries[0].id,"legacy");
    assert_eq!(bytes(temp.path()),matrix);
}

#[test]
fn ledger113_history_validates_binding_filters_and_distinguishes_absent_empty_and_invalid_schema(){
    let temp=tempfile::tempdir().unwrap();let path=temp.path().join("diamond_spending.sqlite3");
    let accounts=[account("a",Channel::Gjx,7,"ns_300")];let q=history113_query();
    for bad in [
        HistoryQuery{rid:8,..q.clone()},HistoryQuery{server_id:"ns_301".into(),..q.clone()},
        HistoryQuery{from_day:Some(22001),to_day:Some(22000),..q.clone()},HistoryQuery{to_day:Some(-1),..q.clone()},
        HistoryQuery{state:Some("settled".into()),..q.clone()},HistoryQuery{category:Some("typo".into()),..q.clone()},
        HistoryQuery{limit:0,..q.clone()},HistoryQuery{limit:101,..q.clone()},
    ] {assert!(history(None,&accounts,&bad).is_err());}
    for p in [None,Some(path.as_path())]{
        let v=history(p,&accounts,&q).unwrap();assert!(!v.available&&!v.initialized&&v.entries.is_empty()&&v.total==0);
    }
    assert!(bytes(temp.path()).is_empty());
    let db=Connection::open(&path).unwrap();db.execute_batch("CREATE TABLE old_schema(k TEXT)").unwrap();drop(db);
    let last=bytes(temp.path());let v=history(Some(&path),&accounts,&q).unwrap();
    assert!(v.available&&!v.initialized);assert_eq!(bytes(temp.path()),last);
    let db=fixture(&path);drop(db);
    let last=bytes(temp.path());let v=history(Some(&path),&accounts,&q).unwrap();
    assert!(v.available&&v.initialized&&v.total==0&&v.entries.is_empty());assert_eq!(bytes(temp.path()),last);
    let db=Connection::open(&path).unwrap();db.execute_batch("ALTER TABLE entries ADD COLUMN unexpected TEXT").unwrap();drop(db);
    let last=bytes(temp.path());assert!(history(Some(&path),&accounts,&q).unwrap_err().contains("结构"));assert_eq!(bytes(temp.path()),last);
}

#[test]
fn original_sqlite_known_accounted_old_pending_aliases_and_foreign_roles_are_read_without_writes(){
    let temp=tempfile::tempdir().unwrap();let path=temp.path().join("diamond_spending.sqlite3");
    let first=account("first",Channel::Gjx,42,"s1");let alias=account("alias",Channel::H365,42,"s1");let foreign=account("foreign",Channel::Gjx,42,"s2");
    let day=server_day(NOW).unwrap();let db=fixture(&path);
    row(&db,"known",&digest(&first),day,"tower",20,Some(17),9,"confirmed");
    row(&db,"accounted",&digest(&alias),day,"quickbattle",50,Some(50),400,"accounted");
    row(&db,"old-pending",&digest(&first),day-2,"dispatch",60,None,0,"pending");
    row(&db,"today-pending",&digest(&alias),day,"merchant",30,None,0,"pending");
    row(&db,"cancelled",&digest(&first),day,"other",300,None,0,"cancelled");
    row(&db,"old-accounted",&digest(&first),day-1,"quickbattle",40,Some(40),90,"accounted");
    row(&db,"foreign-server",&digest(&foreign),day,"tower",800,Some(800),0,"confirmed");
    row(&db,"foreign-account",&identity("not-saved","gjx",42,"s1").unwrap(),day,"tower",900,Some(900),0,"confirmed");drop(db);
    let before=bytes(temp.path());let view=read(&path,&[first,alias],NOW).unwrap();
    assert!(view.available&&view.initialized);assert_eq!(view.day,day);assert_eq!(view.rows.len(),1);
    let value=&view.rows[0];assert_eq!(value.aliases.len(),2);assert_eq!((value.rid,value.server_id.as_str()),(42,"s1"));
    assert_eq!(value.totals,Totals{spent:67,confirmed_spent:17,accounted:50,income:9,pending:90,pending_count:2,reserved_today:100});
    assert_eq!(value.categories["tower"].spent,17);assert_eq!(value.categories["quickbattle"].accounted,50);
    assert_eq!(value.entries.len(),6);assert!(value.entries.iter().any(|e|e.id=="old-accounted"&&e.state=="accounted"));
    assert!(value.entries.iter().any(|e|e.id=="old-pending"&&e.alias.as_ref().is_some_and(|a|a.id=="first")));
    assert_eq!(bytes(temp.path()),before);
    let next=read(&path,&[account("first",Channel::Gjx,42,"s1"),account("alias",Channel::H365,42,"s1")],NOW+86400).unwrap();
    assert_eq!(next.rows[0].totals.spent,0);assert_eq!(next.rows[0].totals.pending,90);
    assert!(next.rows[0].entries.iter().any(|e|e.id=="accounted"&&e.state=="accounted"));assert_eq!(bytes(temp.path()),before);
}

#[test]
fn ledger113_native_role_bindings_keep_entries_visible_after_replacing_saved_alias() {
    use crate::spending::{Error,Gate,Options,Policy};
    let temp=tempfile::tempdir().unwrap();
    let path=temp.path().join("diamond_spending.sqlite3");
    let original=account("original",Channel::Gjx,7,"ns_300");
    let current=account("current",Channel::H365,7,"ns_300");
    let side=account("other-server",Channel::Gjx,7,"ns_301");
    let gate=|a:&Summary|{
        let r=a.primary_role.as_ref().unwrap();
        Gate::new(&path,&a.account,a.channel.id(),r.rid,&r.server_id,Policy::default()).unwrap()
    };
    let mut charged=gate(&original).begin("tower",20,4000,NOW,Options::default()).unwrap();
    charged.mark_sent(NOW).unwrap();
    charged.confirm(20,3).unwrap();
    let mut pending=gate(&original).begin("dispatch",50,4000,NOW,Options::default()).unwrap();
    pending.mark_sent(NOW).unwrap();
    assert!(matches!(gate(&current).begin("dispatch",50,4000,NOW+86400,Options::default()),Err(Error::Pending)));
    let mut side_debit=gate(&side).begin("dispatch",50,4000,NOW,Options::default()).unwrap();
    side_debit.mark_sent(NOW).unwrap();
    let db=Connection::open(&path).unwrap();
    row(&db,"legacy-unbound",&digest(&original),server_day(NOW).unwrap(),"dispatch",60,None,0,"pending");
    drop(db);
    let original_bytes=bytes(temp.path());
    let view=read(&path,&[current.clone(),side.clone()],NOW).unwrap();
    assert_eq!(view.rows.len(),2);
    let role=&view.rows[0];
    assert_eq!((role.totals.spent,role.totals.income,role.totals.pending,role.totals.pending_count),(20,3,50,1));
    assert!(role.entries.iter().all(|e|e.alias.is_none()));
    assert_eq!(view.rows[1].entries[0].alias.as_ref().unwrap().id,"other-server");
    let q=history113_query();
    let page=history(Some(&path),&[current.clone(),side.clone()],&q).unwrap();
    assert_eq!(page.total,2);
    assert!(page.entries.iter().all(|e|e.alias.is_none()&&e.id!="legacy-unbound"));
    let pending=history(Some(&path),&[current.clone(),side],&HistoryQuery{state:Some(UNVERIFIED_FILTER.into()),..q.clone()}).unwrap();
    assert_eq!(pending.total,1);
    assert_eq!(pending.entries[0].state,"pending");
    assert_eq!(pending.entries[0].reserved,50);
    let mixed=history(Some(&path),&[current,original],&q).unwrap();
    assert_eq!(mixed.total,3);
    assert!(mixed.entries.iter().all(|e|e.alias.as_ref().unwrap().id=="original"));
    assert_eq!(bytes(temp.path()),original_bytes);
}

#[test]
fn ledger113_conflicting_saved_and_native_role_bindings_do_not_reassign_a_debit() {
    use crate::spending::{Gate,Options,Policy};
    let temp=tempfile::tempdir().unwrap();
    let path=temp.path().join("diamond_spending.sqlite3");
    let original=account("original",Channel::Gjx,7,"ns_300");
    let side=account("other-server",Channel::Gjx,7,"ns_301");
    let gate=Gate::new(&path,&original.account,original.channel.id(),7,"ns_300",Policy::default()).unwrap();
    let mut debit=gate.begin("dispatch",50,4000,NOW,Options::default()).unwrap();
    debit.mark_sent(NOW).unwrap();
    let db=Connection::open(&path).unwrap();
    db.execute("UPDATE entry_role_bindings_v1 SET role_key=?", [role_key(&groups(&[side.clone()]).unwrap().0[0]).unwrap()]).unwrap();
    drop(db);
    let original_bytes=bytes(temp.path());
    let accounts=[original,side];
    assert!(read(&path,&accounts,NOW).is_err());
    assert!(history(Some(&path),&accounts,&history113_query()).is_err());
    assert_eq!(bytes(temp.path()),original_bytes);
}

#[test]
fn missing_database_and_parent_are_not_created(){
    let temp=tempfile::tempdir().unwrap();let path=temp.path().join("absent/diamond_spending.sqlite3");
    let view=read(&path,&[account("one",Channel::Gjx,1,"s1")],NOW).unwrap();
    assert!(!view.available&&!view.initialized);assert_eq!(view.rows[0].totals,Totals::default());assert_eq!(fs::read_dir(temp.path()).unwrap().count(),0);
}

#[test]
fn old_database_without_entries_is_not_upgraded(){
    let temp=tempfile::tempdir().unwrap();let path=temp.path().join("diamond_spending.sqlite3");
    let db=Connection::open(&path).unwrap();db.execute_batch("CREATE TABLE original_unknown(key TEXT);INSERT INTO original_unknown VALUES ('keep')").unwrap();drop(db);
    let before=bytes(temp.path());let value=read(&path,&[],NOW).unwrap();assert!(value.available&&!value.initialized);assert_eq!(bytes(temp.path()),before);
}

#[test]
fn foreign_schema_or_invalid_state_is_refused_without_mutation(){
    let temp=tempfile::tempdir().unwrap();let path=temp.path().join("diamond_spending.sqlite3");
    let db=Connection::open(&path).unwrap();db.execute_batch("CREATE TABLE entries(id TEXT PRIMARY KEY, payload TEXT)").unwrap();drop(db);
    let before=bytes(temp.path());assert!(read(&path,&[],NOW).is_err());assert_eq!(bytes(temp.path()),before);
    fs::remove_file(&path).unwrap();let db=fixture(&path);row(&db,"invalid",&"0".repeat(64),server_day(NOW).unwrap(),"other",2,None,0,"settled");drop(db);
    let before=bytes(temp.path());assert!(read(&path,&[],NOW).is_err());assert_eq!(bytes(temp.path()),before);
}

#[test]
fn wal_is_explicitly_refused_without_creating_shm_or_ignoring_uncheckpointed_rows(){
    let temp=tempfile::tempdir().unwrap();let path=temp.path().join("diamond_spending.sqlite3");let db=fixture(&path);
    db.execute_batch("PRAGMA journal_mode=WAL").unwrap();drop(db);let before=bytes(temp.path());
    assert!(read(&path,&[],NOW).unwrap_err().contains("WAL"));assert_eq!(bytes(temp.path()),before);
}

#[test]
fn physical_replacement_is_rejected_or_prevented_by_the_original_read_handle(){
    let temp=tempfile::tempdir().unwrap();let path=temp.path().join("diamond_spending.sqlite3");let db=fixture(&path);drop(db);
    let replacement=temp.path().join("replacement.sqlite3");let db=fixture(&replacement);db.execute_batch("CREATE TABLE foreign_marker(v INTEGER)").unwrap();drop(db);
    let before=fs::read(&path).unwrap();let mut replaced=false;let backup=temp.path().join("original.sqlite3");
    let result=read_checked(&path,&[],NOW,||{
        match fs::rename(&path,&backup){
            Ok(())=>{fs::rename(&replacement,&path).unwrap();replaced=true;},
            Err(error)=>{assert!(cfg!(windows));assert!(error.kind()==std::io::ErrorKind::PermissionDenied||matches!(error.raw_os_error(),Some(5|32)));assert_eq!(fs::read(&path).unwrap(),before);},
        }Ok(())
    });
    if replaced{assert!(result.is_err());assert_eq!(fs::read(backup).unwrap(),before);}else{assert!(result.is_ok());assert_eq!(fs::read(path).unwrap(),before);}
}

#[test]
fn caller_cannot_supply_relative_or_arbitrary_database_leaf(){
    assert!(read(Path::new("diamond_spending.sqlite3"),&[],NOW).is_err());let temp=tempfile::tempdir().unwrap();assert!(read(&temp.path().join("other.sqlite3"),&[],NOW).is_err());
}

#[test]
fn dispatch_original_orders_costs_missing_amounts_days_and_saved_aliases_are_separate(){
    let temp=tempfile::tempdir().unwrap();let path=temp.path().join("diamond_spending.sqlite3");
    let mut saved=account("original",Channel::Gjx,42,"s1");saved.enabled=true;
    let mut alias=account("alias",Channel::H365,42,"s1");alias.enabled=true;
    assert_eq!(dispatch_summary(&path,&saved,NOW).unwrap(),None);
    let db=fixture(&path);let day=server_day(NOW).unwrap();let owner=digest(&saved);
    db.execute_batch("CREATE TABLE dispatch_rewards(identity TEXT NOT NULL,order_key TEXT NOT NULL,day INTEGER NOT NULL,diamonds INTEGER,state TEXT NOT NULL,PRIMARY KEY(identity,order_key))").unwrap();
    for (i,(when,amount,state)) in [(day,Some(60),"confirmed"),(day-1,Some(40),"confirmed"),(day,None,"confirmed"),(day-1,Some(90),"assigned"),(day,None,"pending")].into_iter().enumerate(){
        db.execute("INSERT INTO dispatch_rewards VALUES(?,?,?,?,?)",rusqlite::params![owner,format!("{i:064x}"),when,amount,state]).unwrap();
    }
    db.execute("INSERT INTO dispatch_rewards VALUES(?,?,?,200,'confirmed')",rusqlite::params![digest(&alias),"0".repeat(64),day]).unwrap();
    row(&db,"paid",&owner,day-1,"dispatch",30,Some(30),0,"confirmed");
    row(&db,"old-accounted",&owner,day-2,"dispatch",55,Some(55),0,"accounted");
    row(&db,"pending",&owner,day-2,"dispatch",25,None,0,"pending");
    row(&db,"other",&owner,day,"tower",20,Some(20),0,"confirmed");drop(db);
    let before=bytes(temp.path());
    assert_eq!(dispatch_summary(&path,&saved,NOW).unwrap().unwrap(),DispatchSummary{
        today_reward:60,reward:100,orders:3,expected:190,assigned:1,uncertain:2,spent:30,accounted:55,pending:1});
    let other=dispatch_summary(&path,&alias,NOW).unwrap().unwrap();assert_eq!((other.reward,other.spent,other.orders),(200,0,1));
    assert_eq!(dispatch_summary(&path,&saved,NOW+86400).unwrap().unwrap().today_reward,0);
    assert_eq!(bytes(temp.path()),before);
    let db=Connection::open(&path).unwrap();db.execute("UPDATE dispatch_rewards SET state='unknown' WHERE identity=?",[owner]).unwrap();drop(db);
    let before=bytes(temp.path());assert!(dispatch_summary(&path,&saved,NOW).is_err());assert_eq!(bytes(temp.path()),before);
}
