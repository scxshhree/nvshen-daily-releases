//! Reuses the original native pass executor and loopback peer; no stored-row authoring.
use super::*;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::transport) struct Pending274 {
    id: String,
    identity: String,
    role_key: String,
    run_id: String,
    day: i64,
    query: u16,
    canonical: String,
    target: String,
    state: String,
    claims: usize,
    progress: String,
    created: i64,
    updated: i64,
}

impl Pending274 {
    pub(in crate::transport) fn identity274(&self) -> &str {
        &self.identity
    }
}

pub(in crate::transport) fn options274() -> Value {
    options()
}

pub(in crate::transport) fn pending274(source: &Path) -> Pending274 {
    let db = rusqlite::Connection::open_with_flags(
        source.join("diamond_spending.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    assert_eq!(
        db.query_row::<u32, _, _>("SELECT COUNT(*) FROM battlepass_runs", [], |row| row.get(0))
            .unwrap(),
        1
    );
    let row = db
        .query_row(
            "SELECT id,identity,role_key,run_id,day,query,canonical,target_json,state,confirmed_claims,progress_json,created,updated FROM battlepass_runs",
            [],
            |row| {
                Ok(Pending274 {
                    id: row.get(0)?,
                    identity: row.get(1)?,
                    role_key: row.get(2)?,
                    run_id: row.get(3)?,
                    day: row.get(4)?,
                    query: row.get(5)?,
                    canonical: row.get(6)?,
                    target: row.get(7)?,
                    state: row.get(8)?,
                    claims: row.get(9)?,
                    progress: row.get(10)?,
                    created: row.get(11)?,
                    updated: row.get(12)?,
                })
            },
        )
        .unwrap();
    let target: StoredTarget = stored::decode(&row.target).unwrap();
    let progress: Progress = stored::decode(&row.progress).unwrap();
    progress.validate(&target).unwrap();
    assert!(progress.pending());
    assert!(!progress.unknown.is_empty());
    assert_eq!(target.recipe.cost, 0);
    assert_eq!(target.identity, identity());
    assert_eq!(target.rid, 7);
    assert_eq!(target.server, "ns_300");
    assert_eq!(row.identity, target.identity);
    assert_eq!(row.role_key, receipt_key(7, "ns_300").unwrap());
    assert_eq!(row.state, progress.state());
    assert_eq!(row.claims, 0);
    let entries: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='entries')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    if entries {
        assert_eq!(
            db.query_row::<u32, _, _>("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
                .unwrap(),
            0
        );
    }
    row
}

pub(in crate::transport) async fn leave_pending274(
    settings: &Store,
    destination: &Path,
    source: &Path,
) -> Pending274 {
    let snapshot = settings.snapshot().unwrap();
    let options = PassOptions::parse(snapshot.params.get("battlepass")).unwrap();
    let execution = ExecutionAdmission::load(
        settings,
        snapshot.revision.as_deref(),
        &destination.join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let (session, actor, socket, scope) = seeded().await;
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let admission = execution
        .battlepass_run_origin(
            ACCOUNT,
            CHANNEL,
            &role(),
            &session,
            &scope,
            &clock,
            Entry::Canonical,
        )
        .unwrap();
    let mut plan = Plan::new(Profile::MemeOwned);
    plan.fault = Fault::NegativeAck;
    let server = peer(
        socket,
        plan,
        options,
        actor.index as usize,
        settings.clone(),
        snapshot.revision,
    );
    let actor = tokio::spawn(actor.run());
    let summary = session
        .run_battlepass(admission, &CancellationToken::new())
        .await
        .unwrap();
    session.close().await;
    tokio::time::timeout(WAIT, actor).await.unwrap().unwrap();
    let trace = server.finish().await;
    clear_hook();
    assert_eq!(summary.kind, Kind::Failed, "{}", summary.detail);
    assert_eq!(summary.done, 0);
    let writes: Vec<_> = trace
        .commands
        .iter()
        .copied()
        .filter(|command| MUTATIONS.contains(command))
        .collect();
    assert_eq!(writes, [29622]);
    let row = pending274(source);
    let progress: Progress = stored::decode(&row.progress).unwrap();
    assert_eq!(progress.steps.len(), 1);
    assert!(progress.steps[0].wire.is_some());
    assert_eq!(progress.steps[0].ack.as_ref().unwrap().data["flag"], 0);
    assert!(progress.steps[0].after.is_none());
    row
}

/// Original Pass producer/Actor/peer, with a real blackshop donor table.
pub(in crate::transport) fn blackshop_reverse(from:&Path,blocked:bool,late:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=()>+'_>>{Box::pin(async move{
    let source=rusqlite::Connection::open_with_flags(from,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(source.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
    let sql:String=source.query_row("SELECT sql FROM sqlite_master WHERE name='blackshop_attempts_v1'",[],|row|row.get(0)).unwrap();
    let mut statement=source.prepare("SELECT id,identity,role_key,record_json FROM blackshop_attempts_v1 ORDER BY rowid").unwrap();
    let rows=statement.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert!(!rows.is_empty());drop(statement);drop(source);
    let original_bytes=fs::read(from).unwrap();let mut original=OriginalFixture::new(options());let target=original.source.path().join("diamond_spending.sqlite3");
    let reached=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let point=reached.clone();let resumed=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let after=resumed.clone();let mut waiting=None;
    if late{
        let(done,wait)=std::sync::mpsc::channel();waiting=Some(wait);
        crate::economic::battlepass::review_v8::arm("socket-before-lock",Box::new(move||{
            let db=rusqlite::Connection::open(&target).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM battlepass_runs",[],|row|row.get(0)).unwrap(),1);
            db.execute_batch("BEGIN EXCLUSIVE").unwrap();point.store(true,std::sync::atomic::Ordering::SeqCst);
            std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));db.execute_batch(&sql).unwrap();for row in rows{db.execute("INSERT INTO blackshop_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}db.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});
            crate::economic::battlepass::review_v8::arm("socket-after-lock",Box::new(move||after.store(true,std::sync::atomic::Ordering::SeqCst)));
        }));
    }else{
        fs::copy(from,&target).unwrap();original.admission=ExecutionAdmission::load(&original.store,original.revision.as_deref(),&original._destination.path().join("free-rewards-v1.sqlite3")).unwrap();
    }
    let result=run(&original,Entry::Canonical,Plan::new(Profile::MemeOwned)).await;
    if let Some(wait)=waiting{wait.recv_timeout(Duration::from_secs(5)).expect("real Pass socket/SQL wait was not reached");assert!(reached.load(std::sync::atomic::Ordering::SeqCst));assert!(resumed.load(std::sync::atomic::Ordering::SeqCst));}
    let writes=result.trace.commands.iter().filter(|command|MUTATIONS.contains(command)).count();
    if blocked{assert!(result.summary.as_ref().map_or(true,|summary|summary.done==0));assert_eq!(writes,0);}else{assert_eq!(result.summary.as_ref().unwrap().done,1);assert_eq!(writes,1);assert!(original.rows().iter().all(|row|!row.progress.pending()));}
    assert_eq!(fs::read(from).unwrap(),original_bytes);
})}
