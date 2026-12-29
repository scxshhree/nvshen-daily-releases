//! Regression payload for the original first-use JournalCustody capture path.
use super::*;

type Hook274 = (&'static str, Box<dyn FnOnce()>);
thread_local! {
    static JOURNAL_HOOK274: RefCell<Option<Hook274>> = const { RefCell::new(None) };
}
struct Reset274;
impl Drop for Reset274 {
    fn drop(&mut self) { let _ = JOURNAL_HOOK274.with(|slot| slot.borrow_mut().take()); }
}
pub(super) fn test_point274(point: &'static str) {
    let callback = JOURNAL_HOOK274.with(|slot| {
        let mut hook = slot.borrow_mut();
        if hook.as_ref().is_some_and(|(expected, _)| *expected == point) {
            hook.take().map(|(_, callback)| callback)
        } else { None }
    });
    if let Some(callback) = callback { callback(); }
}
fn install274(point: &'static str, callback: impl FnOnce() + 'static) -> Reset274 {
    JOURNAL_HOOK274.with(|slot| {
        assert!(slot.borrow().is_none());
        *slot.borrow_mut() = Some((point, Box::new(callback)));
    });
    Reset274
}
fn daily_options274() -> Value {
    json!({"times":3,"target_wins":1,"daily_five":true,"daily_only":false,
        "max_fights":1,"max_buy":0,"is_auto":true,"pick":"weakest"})
}

#[tokio::test]
async fn arena274_original_initial_capture_from_missing_journal_settles_first_free_daily_match() {
    let fixture = fixture235(daily_options274()).await;
    let path = fixture.journal();
    assert!(!path.try_exists().unwrap(), "fixture must not precreate the native journal");
    let observed = Arc::new(AtomicBool::new(false));
    let recorded = observed.clone();
    let captured = path.clone();
    let _reset = install274("journal-captured274", move || {
        assert!(captured.is_file(), "original production capture creates the working file");
        recorded.store(true, Ordering::SeqCst);
    });
    let run = run235(fixture, ArenaWorld235::new(0), ArenaFault235::None).await;
    assert!(observed.load(Ordering::SeqCst));
    let report = run.report.unwrap();
    assert_eq!(report.settled, 1);
    assert_eq!(report.wins, 1);
    assert!(report.goal_reached);
    assert!(!report.pending);
    assert_eq!(run.trace.draws.len(), 1);
    assert_eq!(run.trace.draws[0]["is_auto"], 0);
    assert!(!run.trace.commands.iter().any(|command| [20206,20207,20209].contains(command)));
    let rows = states235(&path);
    assert_eq!(rows.len(), 1);
    assert_eq!(serde_json::from_str::<Value>(&rows[0].1).unwrap()["state"], "complete");
}

#[tokio::test]
async fn arena274_original_initial_capture_legacy_five_wins_has_no_challenge_and_keeps_old_bytes() {
    let mut options = daily_options274();
    options["target_wins"] = json!(5);
    let fixture = fixture235(options).await;
    let legacy = fixture.source.join("arena_daily_wins.sqlite3");
    let db = Connection::open(&legacy).unwrap();
    db.execute_batch("CREATE TABLE daily_wins (rid INTEGER NOT NULL, server TEXT NOT NULL, day INTEGER NOT NULL,wins INTEGER NOT NULL,pending INTEGER NOT NULL,PRIMARY KEY (rid, server, day))").unwrap();
    db.execute("INSERT INTO daily_wins VALUES (7,'ns_300',?,5,0)", [(i64::from(NOW)+28800)/86400]).unwrap();
    drop(db);
    // Bind before invoking so the old ledger is immutable actual initial source input.
    let Fixture {root,source,accounts,settings,authority,actor,peer,..} = fixture;
    drop((authority, actor, peer));
    let original = fs::read(&legacy).unwrap();
    let fixture = Fixture::bind(root, source, accounts, settings, Purpose::Manual).await;
    let path = fixture.journal();
    assert!(!path.try_exists().unwrap(), "fixture must not precreate the native journal");
    let run = run235(fixture, ArenaWorld235::new(0), ArenaFault235::None).await;
    let report = run.report.unwrap();
    assert_eq!(report.settled, 0);
    assert!(report.goal_reached);
    assert!(!report.pending);
    assert!(run.trace.draws.is_empty());
    assert!(!run.trace.commands.iter().any(|command| [20203,20206,20207,20209].contains(command)));
    assert!(path.is_file(), "original production capture owns the working file");
    assert!(states235(&path).is_empty());
    assert_eq!(fs::read(&legacy).unwrap(), original);
}

#[tokio::test]
async fn arena274_original_malformed_existing_journal_refuses_without_challenge_or_rewrite() {
    let fixture = fixture235(daily_options274()).await;
    let path = fixture.journal();
    let malformed = b"not a sqlite native journal";
    fs::write(&path, malformed).unwrap();
    let run = run235(fixture, ArenaWorld235::new(0), ArenaFault235::None).await;
    let report = run.report.unwrap();
    assert_eq!(report.settled, 0);
    assert!(!report.goal_reached);
    assert!(report.stopped.is_some());
    assert!(run.trace.draws.is_empty());
    assert!(!run.trace.commands.contains(&20203));
    assert_eq!(fs::read(&path).unwrap(), malformed);
}

#[tokio::test]
async fn arena274_original_retained_journal_deleted_or_equal_byte_replaced_never_becomes_empty_history() {
    for deleted in [true, false] {
        let fixture = fixture235(daily_options274()).await;
        let path = fixture.journal();
        assert!(!path.try_exists().unwrap());
        let altered = path.clone();
        let observed = Arc::new(AtomicBool::new(false));
        let recorded = observed.clone();
        let _reset = install274("journal-captured274", move || {
            assert!(altered.is_file());
            if deleted { fs::remove_file(&altered).unwrap(); }
            else { equal_replace(&altered); }
            recorded.store(true, Ordering::SeqCst);
        });
        let run = run235(fixture, ArenaWorld235::new(0), ArenaFault235::None).await;
        assert!(observed.load(Ordering::SeqCst));
        let report = run.report.unwrap();
        assert_eq!(report.settled, 0);
        assert!(!report.goal_reached);
        assert!(report.stopped.is_some());
        assert!(run.trace.draws.is_empty());
        assert!(!run.trace.commands.contains(&20203));
        assert_eq!(path.try_exists().unwrap(), !deleted, "original custody must not recreate a removed journal");
        if !deleted { assert!(states235(&path).is_empty()); }
    }
}

#[test]
fn arena274_original_locked_existing_wins_read_is_an_error_not_zero_new_wins() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("diamond_spending.sqlite3");
    let db = Connection::open(&path).unwrap();
    db.pragma_update(None, "user_version", 1).unwrap();
    let custody = crate::settings::recruit::JournalCustody::capture(&path).unwrap();
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    let journal = crate::economic::Journal::for_role(&path, &identity, 7, "ns_300").unwrap();
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    assert!(journal.arena235_wins(20_000).is_err());
    db.execute_batch("ROLLBACK").unwrap();
    custody.current().unwrap();
}

struct Junction274(PathBuf);
impl Drop for Junction274 {
    fn drop(&mut self) { if self.0.try_exists().unwrap_or(false) { fs::remove_dir(&self.0).unwrap(); } }
}
#[tokio::test]
async fn arena274_original_retained_journal_redirect_refuses_without_challenge_or_destination_write() {
    let fixture = fixture235(daily_options274()).await;
    let path = fixture.journal();
    let target = fixture.root.path().join("redirect-target");
    fs::create_dir(&target).unwrap();
    let sentinel = target.join("original-data");
    fs::write(&sentinel, b"unchanged").unwrap();
    let retained = Arc::new(Mutex::new(None::<Junction274>));
    let keep = retained.clone();
    let altered = path.clone();
    let destination = target.clone();
    let _reset = install274("journal-captured274", move || {
        assert!(altered.is_file());
        fs::remove_file(&altered).unwrap();
        let output = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j"]).arg(&altered).arg(&destination).output().unwrap();
        assert!(output.status.success(), "temporary native junction setup failed");
        *keep.lock().unwrap() = Some(Junction274(altered));
    });
    let run = run235(fixture, ArenaWorld235::new(0), ArenaFault235::None).await;
    let report = run.report.unwrap();
    assert_eq!(report.settled, 0);
    assert!(!report.goal_reached);
    assert!(report.stopped.is_some());
    assert!(run.trace.draws.is_empty());
    assert!(!run.trace.commands.contains(&20203));
    assert_eq!(fs::read(&sentinel).unwrap(), b"unchanged");
    assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    drop(retained.lock().unwrap().take().unwrap());
}
