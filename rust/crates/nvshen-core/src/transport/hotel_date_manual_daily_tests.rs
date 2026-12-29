use super::*;
use crate::{
    accounts::{Binding, NewAccount, Store as AccountStore},
    login::{
        service::{
            recruit_read_admission::{fixture::Authority, Purpose},
            ManualDailyPhase::{Completed, Pending, Started},
        },
        Channel,
    },
    run_scope::Constraints,
};
use rusqlite::{Connection, OpenFlags};
use std::{fs, path::Path};

#[tokio::test]
async fn manual_daily_local_workspace_hotel_date_resume_only_proven_unsent_last_node() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path().join("settings.protected"));
    let saved = store.create_local_workspace(None).unwrap();
    let saved = store.save_task(saved.revision.as_deref(),"date",
        json!({"times":1,"partner":10512,"plot":103,"skip":false})).unwrap();
    store.inject_external_change_for_test(saved.revision.as_deref(),|document|{
        document["params"]["actchain"]=json!({"retry_keys":["date"]});
    }).unwrap();
    let accounts=AccountStore::new(root.path().join("accounts.protected"));
    let mut row=NewAccount::temporary("date-fixture".into(),"synthetic-password".into(),Channel::Gjx);
    row.binding=Some(Binding{rid:7,server_id:"ns_300".into(),name:"Fixture".into()});
    accounts.add(None,row).unwrap();
    let mut calls=0;
    super::super::set_final_date_boundary(Some(Box::new(move |_,_,after_sql|{
        if !after_sql {
            calls+=1;
            if calls==5 {return Err(Error::before(Cause::Disconnected));}
        }
        Ok(())
    })));
    let (_,first)=Box::pin(run_manual(root.path(),"date-fixture",7,NOW as u32,Fault::None)).await;
    super::super::set_final_date_boundary(None);
    let commands=|report:&Report| report.commands.iter().filter_map(|(c,v)| match c {
        11023=>Some(0),11024=>v["progress"].as_u64(),_=>None
    }).collect::<Vec<_>>();
    assert_eq!(commands(&first),[0,13,21,27]);
    let (_,drift)=Box::pin(run_manual(root.path(),"date-fixture",7,NOW as u32+30,Fault::ResumeWrongPoints)).await;
    assert!(commands(&drift).is_empty());
    let (batch,last)=Box::pin(run_manual(root.path(),"date-fixture",7,NOW as u32+60,Fault::ResumeLast)).await;
    assert_eq!(commands(&last),[40],"{:?}",batch.results.iter().map(|r|&r.detail).collect::<Vec<_>>());
    assert!(batch.remaining.is_empty(),"{:?}",batch.stop_reason);
    let db=Connection::open(root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let (state,before):(String,String)=db.query_row("SELECT state,before_json FROM hotel_date_steps WHERE idx=4",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(state,"confirmed");
    assert_eq!(serde_json::from_str::<Value>(&before).unwrap()["previousNotSent"]["after"]["notSent"],true);
}

#[tokio::test]
async fn manual_daily_local_workspace_hotel_date_confirms_four_nodes_before_submitting() {
    manual_case(false).await;
}

#[tokio::test]
async fn manual_daily_local_workspace_hotel_date_lost_node_is_not_replayed_after_alias_replacement()
{
    manual_case(true).await;
}

#[test]
fn manual_daily_local_workspace_hotel_date_public_preflight_requires_original_lock() {
    let root = tempfile::tempdir().unwrap();
    let settings = Store::new(root.path().join("settings.protected"));
    let journal = root.path().join("free-rewards-v1.sqlite3");
    let saved = settings.create_local_workspace(None).unwrap();
    let admission =
        ExecutionAdmission::load(&settings, saved.revision.as_deref(), &journal).unwrap();
    let lock = root.path().join("legacy").join("unattended.lock");
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock)
        .unwrap();
    fs2::FileExt::try_lock_exclusive(&file).unwrap();
    let preflight = || admission.hotel_date_public_preflight("fixture", "gjx", 7, "ns_300");
    assert!(preflight().is_err());
    assert!(!journal.exists());
    drop(file);
    assert!(preflight().is_ok());
    fs::rename(&lock, lock.with_extension("old")).unwrap();
    assert!(preflight().is_err());
    assert!(
        !lock.exists(),
        "preflight recreated the missing workspace lock"
    );
    let _replacement = fs::File::create(&lock).unwrap();
    assert!(preflight().is_err());
    assert!(!journal.exists());
}

#[inline(never)]
fn manual_case(lost_reply: bool) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(manual_case_inner(lost_reply))
}

async fn manual_case_inner(lost_reply: bool) {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("settings.protected");
    let settings = Store::new(settings_path.clone());
    let saved = settings.create_local_workspace(None).unwrap();
    let original = json!({"times":1,"partner":10512,"plot":103,"skip":false});
    let saved = settings
        .save_task(saved.revision.as_deref(), "date", original)
        .unwrap();
    settings
        .inject_external_change_for_test(saved.revision.as_deref(), |document| {
            document["params"]["actchain"] = json!({"retry_keys":["date"]});
        })
        .unwrap();
    let settings_before = fs::read(&settings_path).unwrap();
    let accounts_path = root.path().join("accounts.protected");
    let accounts = AccountStore::new(accounts_path.clone());
    let mut revision = None;
    for account in ["date-fixture", "date-other-role"] {
        let mut row =
            NewAccount::temporary(account.into(), "synthetic-password".into(), Channel::Gjx);
        let rid = if account == "date-fixture" { 7 } else { 8 };
        row.binding = Some(Binding {
            rid,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
        });
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
    let accounts_before = fs::read(&accounts_path).unwrap();
    let journal = root.path().join("free-rewards-v1.sqlite3");
    let history = crate::history::Store::new(&root.path().join("run-history-v1.sqlite3"));
    let fault = if lost_reply {
        Fault::NodeEof
    } else {
        Fault::None
    };
    let (batch, report) = Box::pin(run_manual(
        root.path(),
        "date-fixture",
        7,
        NOW as u32,
        fault,
    ))
    .await;
    assert!(
        report.clean && report.errors.is_empty(),
        "{:?}",
        report.errors
    );
    let writes: Vec<_> = report
        .commands
        .iter()
        .filter_map(|(cmd, value)| match cmd {
            11023 => Some(value["plot_id"].as_u64().unwrap()),
            11024 => Some(value["progress"].as_u64().unwrap()),
            _ => None,
        })
        .collect();
    let record = history
        .get(batch.history_id.as_deref().unwrap())
        .unwrap()
        .unwrap();
    let phases: Vec<_> = record
        .steps
        .iter()
        .map(|row| (row.task.as_str(), row.phase))
        .collect();
    let db = Connection::open_with_flags(&journal, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let (state, target, prefix, after): (String, String, String, Option<String>) = db
        .query_row(
            "SELECT state,target_json,prefix_json,after_json FROM hotel_date_runs",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    let target: Value = serde_json::from_str(&target).unwrap();
    let prefix: Vec<Value> = serde_json::from_str(&prefix).unwrap();
    assert_eq!(
        target["role"],
        json!({"rid":7,"server":"ns_300"})
    );
    assert_eq!(target["tier"]["plot"], 103);
    assert_eq!(target["tier"]["times"], 1);
    drop(db);
    assert_eq!(fs::read(&accounts_path).unwrap(), accounts_before);

    if lost_reply {
        assert_eq!(phases, [("date", Started), ("date", Pending)]);
        assert_eq!(writes, [103, 13, 21]);
        assert_eq!(state, "attempted");
        assert!(after.is_none());
        assert_eq!(prefix.len(), 2);
        let before = fs::read(&journal).unwrap();
        let saved = accounts.snapshot().unwrap();
        let id = &saved
            .accounts
            .iter()
            .find(|row| row.account == "date-fixture")
            .unwrap()
            .id;
        let saved = accounts.remove(saved.revision.as_deref(), id).unwrap();
        let mut alias = NewAccount::temporary(
            "date-alias".into(),
            "synthetic-password".into(),
            Channel::Gjx,
        );
        alias.binding = Some(Binding {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
        });
        accounts.add(saved.revision.as_deref(), alias).unwrap();

        let (next, report) = Box::pin(run_manual(
            root.path(),
            "date-alias",
            7,
            NOW as u32 + 86400,
            Fault::None,
        ))
        .await;
        assert!(
            report.clean && report.errors.is_empty(),
            "{:?}",
            report.errors
        );
        assert!(next.remaining.contains(&"date".into()));
        assert!(!report
            .commands
            .iter()
            .any(|(cmd, _)| [11025, 11027, 11023, 11024, 10406].contains(cmd)));
        let record = history
            .get(next.history_id.as_deref().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(
            record
                .steps
                .iter()
                .map(|row| (row.task.as_str(), row.phase))
                .collect::<Vec<_>>(),
            [("date", Started), ("date", Pending)]
        );
        assert_eq!(fs::read(&journal).unwrap(), before);

        let (other, report) = Box::pin(run_manual(
            root.path(),
            "date-other-role",
            8,
            NOW as u32 + 86400,
            Fault::None,
        ))
        .await;
        assert!(
            report.clean && report.errors.is_empty(),
            "{:?}",
            report.errors
        );
        assert_eq!(
            other.results[0].kind,
            Kind::Completed,
            "{:?}",
            other.stop_reason
        );
        assert!(report.commands.iter().any(|(cmd, _)| *cmd == 11023));
    } else {
        assert_eq!(
            phases,
            [
                ("date", Started),
                ("date", Completed),
                ("actdaily", Started),
                ("actdaily", Completed)
            ]
        );
        assert_eq!(writes, [103, 13, 21, 27, 40]);
        assert_eq!(state, "confirmed");
        assert!(after.is_some());
        assert_eq!(prefix.len(), 5);
        assert_eq!(batch.results[0].kind, Kind::Completed);
        assert_eq!(batch.results[0].done, 1);
        assert!(batch.remaining.is_empty(), "{:?}", batch.stop_reason);
    }
    assert_eq!(fs::read(&settings_path).unwrap(), settings_before);
    assert!(!root.path().join("legacy").join("task_params.json").exists());
    assert!(!root.path().join("legacy").join("unattended.json").exists());
}

async fn run_manual(
    root: &Path,
    account: &str,
    rid: u32,
    now: u32,
    fault: Fault,
) -> (crate::tasks::Batch, Report) {
    let store = Store::new(root.join("settings.protected"));
    let saved = store.snapshot().unwrap();
    let journal = root.join("free-rewards-v1.sqlite3");
    let admission = ExecutionAdmission::load(&store, saved.revision.as_deref(), &journal).unwrap();
    let accounts = AccountStore::new(root.join("accounts.protected"));
    let snapshot = accounts.snapshot().unwrap();
    let id = &snapshot
        .accounts
        .iter()
        .find(|row| row.account == account)
        .unwrap()
        .id;
    let selection = accounts
        .select_batch(snapshot.revision.as_deref(), std::slice::from_ref(id))
        .unwrap();
    let guard = selection.guard_for(id).unwrap().unwrap();
    let (session, mut actor, mut peer, scope, _) =
        close_diagnostic_tests::seeded_actor274(rid, now).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    peer.write_all(&frame(
        10302,
        json!({"lev":80,"activity":120,"coin":90000,"gold":100,"red_gold":7}),
    ))
    .await
    .unwrap();
    tokio::time::timeout(WAIT, actor.stream.readable())
        .await
        .unwrap()
        .unwrap();
    actor.drain_scope_input().unwrap();
    let clock = actor.native_clock.as_ref().unwrap();
    let control = Control {
        source: root.join("legacy").join("task_params.json"),
        journal,
        store,
        revision: saved.revision,
        cancel: CancellationToken::new(),
        origin: clock.sampled_at_for_test(),
        quota: 5,
    };
    let clock = clock.observation(session.scope_nonce()).unwrap();
    let role = Role {
        rid,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let authority = Authority::selected_account274(
        &root.join("leases"),
        session,
        scope,
        clock,
        Constraints::role_day(),
        admission,
        guard,
        Purpose::Daily,
        role,
        account,
    )
    .await;
    let (service, execution, http) = authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(2);
    let run = async {
        let result = service
            .run_manual_daily(7, rid, "ns_300".into(), execution, false)
            .await;
        service.disconnect().await;
        result
    };
    let (batch, (), report) = tokio::join!(
        Box::pin(run),
        Box::pin(actor.run()),
        Box::pin(serve_date(peer, fault, control, Some(now)))
    );
    (batch.unwrap(), report)
}
