use super::*;
use crate::migration_transfer::{resume_commit, Gate};
use nvshen_core::migration::{self, generation};
use std::{fs, path::Path};

fn source_with_real_hold(root: &Path) -> Vec<u8> {
    let accounts = nvshen_core::accounts::Store::new(root.join("accounts-v1.json"));
    accounts
        .add(
            None,
            nvshen_core::accounts::NewAccount::temporary(
                "source-hold-fixture".into(),
                "fixture-secret".into(),
                nvshen_core::login::Channel::Gjx,
            ),
        )
        .unwrap();
    let settings = nvshen_core::settings::Store::new(root.join("settings-v1.protected"));
    settings
        .save_workspace(
            None,
            nvshen_core::settings::Workspace {
                dense: false,
                auto_reconnect: false,
                full_approval: false,
            },
            vec![],
        )
        .unwrap();
    migration::export(root, "source-hold-owner-fixture-2026", |_| Ok(())).unwrap();
    assert!(generation::source_hold(root).unwrap());
    fs::read(root.join("transfer-source-hold.protected")).unwrap()
}
async fn drained() -> (LoginService, Batch, StarGod) {
    let login = LoginService::new().unwrap();
    let batch = Batch::new();
    let star = StarGod::default();
    login.begin_power_pause();
    batch.begin_power_pause();
    star.begin_power_pause();
    star.drain_power_pause().await;
    let (_, closed) = tokio::join!(login.drain_power_pause(), batch.drain_power_pause());
    closed.unwrap();
    assert!(!batch.power_care_owned());
    (login, batch, star)
}
fn startup(root: &Path) -> Gate {
    let gate = Gate::default();
    let restored = generation::source_hold(root);
    match restored {
        Ok(false) => {}
        Ok(true) => gate.restore_pause(None),
        Err(error) => gate.restore_pause(Some(error)),
    };
    gate
}
fn pause(login: &LoginService, batch: &Batch, star: &StarGod) {
    login.begin_power_pause();
    batch.begin_power_pause();
    star.begin_power_pause();
}

#[tokio::test]
async fn second_suspend_or_exit_after_drain_preserves_original_hold_on_reconstructed_startup() {
    for exiting in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let original = source_with_real_hold(root.path());
        let (login, batch, star) = drained().await;
        let gate = startup(root.path());
        let permit = gate.resume().unwrap();
        // Deterministic OS callback after drain, before the GUI resume commit.
        let mut model = Model::default();
        if exiting {
            model.exit();
        } else {
            assert!(model.suspend());
        }
        let result = resume_commit(
            permit,
            || transfer_resume_services(&model, &login, &batch, &star).map(|_| ()),
            || generation::clear_source_hold(root.path()),
            || pause(&login, &batch, &star),
        );
        assert!(result.is_err());
        assert_eq!(
            fs::read(root.path().join("transfer-source-hold.protected")).unwrap(),
            original
        );
        assert!(generation::source_hold(root.path()).unwrap());
        assert!(gate.paused() && !gate.busy());
        let restarted = startup(root.path());
        assert!(restarted.active() && restarted.paused());
        assert!(restarted.begin().is_err());
        assert!(batch.power_is_paused());
        assert!(!login.snapshot().await.connected);
    }
}

#[tokio::test]
async fn cancelled_reply_cannot_undo_gui_commit_or_restore_the_gate_pause() {
    let root = tempfile::tempdir().unwrap();
    source_with_real_hold(root.path());
    let (login, batch, star) = drained().await;
    let gate = startup(root.path());
    let permit = gate.resume().unwrap();
    let model = Model::default();
    let (reply, waiting) = tokio::sync::oneshot::channel();
    drop(waiting);
    let result = resume_commit(
        permit,
        || transfer_resume_services(&model, &login, &batch, &star).map(|_| ()),
        || {
            assert!(gate.active() && gate.busy());
            assert!(!batch.power_is_paused());
            assert!(gate.admit_new_work().is_err());
            generation::clear_source_hold(root.path())
        },
        || pause(&login, &batch, &star),
    );
    assert!(reply.send(result).unwrap_err().is_ok());
    assert!(!generation::source_hold(root.path()).unwrap());
    assert!(!gate.active());
    assert!(!startup(root.path()).active());
    assert!(!batch.power_is_paused());
    assert!(login.snapshot().await.selected.is_none());
}

#[tokio::test]
async fn durable_clear_lock_failure_repauses_actual_owners_and_retains_hold() {
    let root = tempfile::tempdir().unwrap();
    let original = source_with_real_hold(root.path());
    let (login, batch, star) = drained().await;
    let gate = startup(root.path());
    let permit = gate.resume().unwrap();
    // Force the owning clear_source_hold lease acquisition to fail after actual
    // native resume prerequisites succeed, rather than returning a fake error.
    let lease = generation::Exclusive::acquire(root.path()).unwrap();
    let model = Model::default();
    assert!(resume_commit(
        permit,
        || transfer_resume_services(&model, &login, &batch, &star).map(|_| ()),
        || {
            // These are real temporarily resumed native owners. Every host
            // start checks the same Gate method before entering any service.
            assert!(!batch.power_is_paused());
            assert!(gate.active() && gate.busy());
            assert!(gate.admit_new_work().is_err());
            generation::clear_source_hold(root.path())
        },
        || pause(&login, &batch, &star),
    )
    .is_err());
    drop(lease);
    assert!(batch.power_is_paused());
    assert!(gate.paused() && !gate.busy());
    assert_eq!(
        fs::read(root.path().join("transfer-source-hold.protected")).unwrap(),
        original
    );
    assert!(generation::source_hold(root.path()).unwrap());
    assert!(startup(root.path()).paused());
}


#[tokio::test]
async fn paused_export_and_restarted_import_foreground_stays_held_until_explicit_device_resume(){
    for imported in [false,true]{
        let root=tempfile::tempdir().unwrap();let original=source_with_real_hold(root.path());
        let accounts=fs::read(root.path().join("accounts-v1.json")).unwrap();
        let settings=fs::read(root.path().join("settings-v1.protected")).unwrap();
        let (login,batch,star)=drained().await;
        let gate=Gate::default();let transfer=gate.begin().unwrap();transfer.quiesce().unwrap();transfer.finish(imported);
        // An imported generation still requires its real process restart.
        let gate=if imported{assert!(gate.restart_required()&&gate.resume().is_err());startup(root.path())}else{gate};
        let mut model=Model::default();assert!(model.power_signal(false,false));let epoch=model.epoch;
        model.worker=Some(epoch);model.power_signal(true,false);
        assert!(!model.settle_held_foreground(epoch,gate.busy()),"drain is required before foreground commit");
        model.clean=true;assert!(model.settle_held_foreground(epoch,gate.busy()));
        assert_eq!(model.phase,Phase::Running);assert!(model.worker.is_none());
        assert!(gate.active()&&gate.paused()&&!gate.busy()&&gate.admit_new_work().is_err());
        assert!(batch.power_is_paused());let view=login.snapshot().await;assert!(!view.connected&&view.selected.is_none());
        assert_eq!(fs::read(root.path().join("transfer-source-hold.protected")).unwrap(),original);
        assert_eq!(fs::read(root.path().join("accounts-v1.json")).unwrap(),accounts);
        assert_eq!(fs::read(root.path().join("settings-v1.protected")).unwrap(),settings);
        let permit=gate.resume().unwrap();
        resume_commit(permit,||transfer_resume_services(&model,&login,&batch,&star).map(|_|()),||{
            assert!(gate.active()&&gate.admit_new_work().is_err());
            assert!(!batch.power_is_paused());generation::clear_source_hold(root.path())
        },||pause(&login,&batch,&star)).unwrap();
        assert!(!gate.active()&&!batch.power_is_paused()&&!generation::source_hold(root.path()).unwrap());
        assert!(!login.snapshot().await.connected,"explicit resume does not reconnect a previous role");
        assert_eq!(fs::read(root.path().join("accounts-v1.json")).unwrap(),accounts);
        assert_eq!(fs::read(root.path().join("settings-v1.protected")).unwrap(),settings);
    }
}

#[tokio::test]
async fn held_foreground_then_second_suspend_exit_or_failed_hold_clear_keeps_native_barriers(){
    for fault in [0,1,2]{
        let root=tempfile::tempdir().unwrap();let original=source_with_real_hold(root.path());let (login,batch,star)=drained().await;
        let gate=startup(root.path());let mut model=Model::default();model.power_signal(false,false);let epoch=model.epoch;
        model.worker=Some(epoch);model.clean=true;model.power_signal(true,false);assert!(model.settle_held_foreground(epoch,false));
        let permit=gate.resume().unwrap();
        let lease=if fault==2{Some(generation::Exclusive::acquire(root.path()).unwrap())}else{None};
        if fault==0{model.power_signal(false,false);}else if fault==1{model.exit();}
        assert!(resume_commit(permit,||transfer_resume_services(&model,&login,&batch,&star).map(|_|()),
            ||generation::clear_source_hold(root.path()),||pause(&login,&batch,&star)).is_err());
        drop(lease);assert!(batch.power_is_paused());assert!(gate.paused()&&gate.admit_new_work().is_err());
        assert_eq!(fs::read(root.path().join("transfer-source-hold.protected")).unwrap(),original);
        assert!(startup(root.path()).paused());assert!(!login.snapshot().await.connected);
    }
}
