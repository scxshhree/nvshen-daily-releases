//! Gift source switch uses the same typed journal; update authority stays in the actual Store capsule.
use super::*;
use std::path::Path;
/// Import already retains its original caretaker shared-lock proof. Serialize
/// the old DB without taking an incompatible exclusive lock on that same file.
pub(crate) struct SourceSwitchGuard {blackshop:crate::settings::blackshop::PythonRoot,db:Option<Connection>,journal:crate::settings::recruit::DeferredJournalCustody,guildbox_root:crate::settings::guildbox::PaidRoot,story:crate::settings::story_sweep::StoryRootCustody,pyramid:crate::settings::pyramid::PyramidRootCustody,labyrinth:crate::settings::labyrinth_exploration::ReplacementOrigin}
#[cfg(all(test,windows))]
thread_local! {static SWITCH_HOOK:std::cell::RefCell<Option<Box<dyn FnOnce(&Path)>>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_switch_hook(hook:Box<dyn FnOnce(&Path)>) {SWITCH_HOOK.with(|slot|assert!(slot.borrow_mut().replace(hook).is_none()));}
impl SourceSwitchGuard {
    pub(crate) fn capture(folder:&Path)->Result<Self,Error> {
        let guildbox_root=crate::settings::guildbox::PaidRoot::capture(folder).map_err(|_|Error::Pending)?;guildbox_root.clear().map_err(|_|Error::Pending)?;
        let story=crate::settings::story_sweep::StoryRootCustody::capture(folder).map_err(|_|Error::Pending)?;
        let pyramid=crate::settings::pyramid::PyramidRootCustody::capture(folder).map_err(|_|Error::Pending)?;
        let blackshop=crate::settings::blackshop::PythonRoot::capture(folder).map_err(|_|Error::Pending)?;
        let labyrinth=crate::settings::labyrinth_exploration::ReplacementOrigin::capture(folder).map_err(|_|Error::Pending)?;
        let path=folder.join("diamond_spending.sqlite3");
        let journal=crate::settings::recruit::DeferredJournalCustody::capture(&path).map_err(|_|Error::Storage)?;
        #[cfg(all(test,windows))]
        if let Some(hook)=SWITCH_HOOK.with(|slot|slot.borrow_mut().take()) {hook(&path);}
        let db=if journal.existed_originally() {
            journal.current().map_err(|_|Error::Storage)?;
            let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|Error::Storage)?;
            db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
            db.execute_batch("BEGIN EXCLUSIVE").map_err(|_|Error::Storage)?;
            Some(db)
        }else{None};
        let guard=Self {blackshop,db,journal,story,guildbox_root,pyramid,labyrinth};guard.check()?;Ok(guard)
    }
    pub(crate) fn check(&self)->Result<(),Error> {
        self.labyrinth.current().map_err(|_|Error::Pending)?;
        self.blackshop.current().map_err(|_|Error::Pending)?;
        self.guildbox_root.clear().map_err(|_|Error::Pending)?;
        self.story.current().map_err(|_|Error::Pending)?;self.pyramid.current().map_err(|_|Error::Pending)?;
        self.guildbox_root.clear().map_err(|_|Error::Pending)?;
        self.journal.current().map_err(|_|Error::Storage)?;
        if let Some(db)=&self.db {
            if crate::diamond_ledger::has_pending_entries(db).map_err(|_| Error::Storage)? {
                return Err(Error::Pending);
            }
            if rows(db)?.iter().any(Record::pending) {return Err(Error::Pending);}
            super::super::arena235::check_replacement_clear(db)?;
            super::super::guildboss::check_replacement_clear(db)?;
            super::super::battlepass::check_replacement_clear(db)?;
            super::super::helper::check_replacement_clear(db)?;
            super::super::heaven::check_replacement_clear(db)?;
            super::super::bossrealm::check_replacement_clear(db)?;
            super::super::guildsecret::check_replacement_clear(db)?;super::super::labyrinth::check_replacement_clear(db)?;
            super::super::endless2::check_replacement_clear(db)?;
            super::super::guildbox::check_replacement_clear(db)?;
            super::super::element::check_replacement_clear(db)?;
            super::check_story_sweep_replacement_clear(db)?;super::super::pyramid::check_replacement_clear(db)?;super::super::blackshop::check_replacement_clear(db)?;super::super::interstellar::check_replacement_clear(db)?;
        }
        self.story.current().map_err(|_|Error::Pending)?;self.pyramid.current().map_err(|_|Error::Pending)?;
        self.guildbox_root.clear().map_err(|_|Error::Pending)?;
        self.journal.current().map_err(|_|Error::Storage)?;
        self.labyrinth.current().map_err(|_|Error::Pending)
    }
}
impl Drop for SourceSwitchGuard {fn drop(&mut self){if let Some(db)=&self.db {let _=db.execute_batch("ROLLBACK");}}}


pub(crate) struct DeploymentGuard(crate::settings::GuildbossReplacementGuard);
impl DeploymentGuard {pub(crate) fn check(&self)->Result<(),String> {self.0.recheck()}}
// Explicit path is a test/helper adapter. Production uses the existing protected
// updater capsule and never guesses EXE parents or APPDATA.
pub(crate) fn deployment_guard_for(_target:&Path,settings_path:&Path)->Result<DeploymentGuard,String> {
    let store=crate::settings::Store::new(settings_path.to_path_buf());
    Ok(DeploymentGuard(store.guildboss_replacement_guard()?))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::{settings::Store, spending::{Gate, Options, Policy}};
    use std::fs;

    const NOW: i64 = 1_762_000_000;

    struct Sources {
        _root: tempfile::TempDir,
        store: Store,
        settings_path: std::path::PathBuf,
        original: std::path::PathBuf,
        incoming: std::path::PathBuf,
        revision: String,
    }

    fn sources() -> Sources {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("original");
        let incoming = root.path().join("incoming");
        let settings_path = root.path().join("settings.protected");
        for folder in [&original, &incoming] {
            fs::create_dir(folder).unwrap();
            fs::write(folder.join("task_params.json"), b"{}").unwrap();
        }
        let store = Store::new(settings_path.clone());
        let revision = store.import_folder(None, &original).unwrap().revision.unwrap();
        Sources { _root: root, store, settings_path, original, incoming, revision }
    }

    #[test]
    fn legacy_ledger_source_switch_preserves_pending_python_entry_and_committed_history() {
        let f = sources();
        let ledger = f.original.join("diamond_spending.sqlite3");
        let db = Connection::open(&ledger).unwrap();
        let identity = crate::spending::identity("legacy-ledger-only", "gjx", 7, "ns_300").unwrap();
        let day = crate::spending::server_day(NOW).unwrap() - 1;
        db.execute_batch(
            "CREATE TABLE entries (
                id TEXT PRIMARY KEY, identity TEXT NOT NULL, day INTEGER NOT NULL,
                category TEXT NOT NULL, reserved INTEGER NOT NULL, spent INTEGER,
                income INTEGER NOT NULL DEFAULT 0, state TEXT NOT NULL,
                created INTEGER NOT NULL, updated INTEGER NOT NULL);",
        ).unwrap();
        db.execute(
            "INSERT INTO entries VALUES ('legacy-unknown', ?1, ?2, 'tower', 20, NULL, 0, 'pending', ?3, ?3),
                                        ('legacy-confirmed', ?1, ?2, 'tower', 20, 20, 0, 'confirmed', ?3, ?3)",
            params![identity, day, NOW - 86400],
        ).unwrap();
        drop(db);
        let settings = fs::read(&f.settings_path).unwrap();
        let pending = fs::read(&ledger).unwrap();
        let error = f.store.import_folder(Some(&f.revision), &f.incoming).unwrap_err();
        assert!(error.contains("待核实"), "{error}");
        assert_eq!(f.store.legacy_source().unwrap(), Some(f.original.canonicalize().unwrap()));
        assert_eq!(fs::read(&f.settings_path).unwrap(), settings);
        assert_eq!(fs::read(&ledger).unwrap(), pending);
        assert!(!f.incoming.join("diamond_spending.sqlite3").exists());

        let saved = f.store.save_desktop_preferences(
            Some(&f.revision),
            crate::settings::desktop::Options { close_to_tray: false, prevent_sleep: true },
        ).unwrap();
        let settings_only = std::collections::BTreeMap::from([(
            "desktop_settings.json".to_owned(),
            br#"{"schema":1,"close_to_tray":true,"prevent_sleep":false}"#.to_vec(),
        )]);
        let zip = crate::settings_backup::encode(&settings_only).unwrap();
        let files = crate::settings_backup::decode(&zip).unwrap();
        let restored = f.store.restore_backup_files(saved.revision.as_deref(), &files).unwrap();
        assert!(f.store.desktop_preferences().unwrap().options.close_to_tray);
        assert_eq!(f.store.legacy_source().unwrap(), Some(f.original.canonicalize().unwrap()));
        assert_eq!(fs::read(&ledger).unwrap(), pending);
        assert!(f.store.import_folder(restored.revision.as_deref(), &f.incoming).is_err());

        let db = Connection::open(&ledger).unwrap();
        assert_eq!(db.execute(
            "UPDATE entries SET state='confirmed', spent=20 WHERE id='legacy-unknown'", [],
        ).unwrap(), 1);
        drop(db);
        let confirmed = fs::read(&ledger).unwrap();
        f.store.import_folder(restored.revision.as_deref(), &f.incoming).unwrap();
        assert_eq!(f.store.legacy_source().unwrap(), Some(f.incoming.canonicalize().unwrap()));
        assert_eq!(fs::read(&ledger).unwrap(), confirmed);
        assert!(!f.incoming.join("diamond_spending.sqlite3").exists());
    }

    #[test]
    fn legacy_ledger_source_switch_observes_a_rust_debit_reserved_before_lock() {
        let f = sources();
        let ledger = f.original.join("diamond_spending.sqlite3");
        let gate = Gate::new(&ledger, "fixture", "gjx", 7, "ns_300", Policy::default()).unwrap();
        gate.begin("tower", 20, 5000, NOW, Options::default()).unwrap().cancel_unsent().unwrap();
        let settings = fs::read(&f.settings_path).unwrap();
        set_switch_hook(Box::new(move |_| {
            gate.begin("tower", 20, 5000, NOW, Options::default()).unwrap().mark_sent(NOW).unwrap();
        }));
        let error = f.store.import_folder(Some(&f.revision), &f.incoming).unwrap_err();
        assert!(error.contains("待核实"), "{error}");
        assert_eq!(fs::read(&f.settings_path).unwrap(), settings);
        let db = Connection::open(&ledger).unwrap();
        assert!(crate::diamond_ledger::has_pending_entries(&db).unwrap());
    }
}
