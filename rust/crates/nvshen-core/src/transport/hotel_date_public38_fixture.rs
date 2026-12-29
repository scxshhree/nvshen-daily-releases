use super::*;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Scenario {
    Normal,
    SplitRoster,
    NoPositive,
    Duplicate,
    WrongBid,
    QuotaTooHigh,
    Source,
    Settings,
    Role,
    Day,
    Rollback,
    SqlRunReserve,
    SqlReserve,
    SqlPrepare,
    QueueQuota,
    QueueRoster,
    NodeEof,
    NodeCancel,
    NodeReceiptFailure,
    RunReceiptFailure,
    FinalError,
    SecondStartFailure,
    DelayedQuota,
}
impl Scenario {
    fn fault(self) -> Fault {
        match self {
            Self::Normal => Fault::None,
            Self::SplitRoster => Fault::SplitRoster,
            Self::NoPositive => Fault::NoPositive,
            Self::Duplicate => Fault::Duplicate,
            Self::WrongBid => Fault::WrongBid,
            Self::QuotaTooHigh => Fault::QuotaTooHigh,
            Self::Source => Fault::Source,
            Self::Settings => Fault::Settings,
            Self::Role => Fault::Role,
            Self::Day => Fault::Day,
            Self::Rollback => Fault::Rollback,
            Self::SqlRunReserve => Fault::SqlRunReserve,
            Self::SqlReserve => Fault::SqlReserve,
            Self::SqlPrepare => Fault::SqlPrepare,
            Self::QueueQuota => Fault::QueueQuota,
            Self::QueueRoster => Fault::QueueRoster,
            Self::NodeEof => Fault::NodeEof,
            Self::NodeCancel => Fault::NodeCancel,
            Self::NodeReceiptFailure => Fault::NodeReceiptFailure,
            Self::RunReceiptFailure => Fault::RunReceiptFailure,
            Self::FinalError => Fault::FinalError,
            Self::SecondStartFailure => Fault::SecondStartFailure,
            Self::DelayedQuota => Fault::DelayedQuota,
        }
    }
}

pub(super) fn extra_response(command: u16) -> Option<Vec<u8>> {
    match command {
        10400 => Some(frame(10400, json!({"quest_list":[]}))),
        _ => None,
    }
}

pub(crate) struct Harness {
    pub(crate) source: tempfile::TempDir,
    pub(crate) destination: tempfile::TempDir,
    pub(crate) store: Store,
    pub(crate) cancel: CancellationToken,
    session: Session,
    actor: tokio::task::JoinHandle<()>,
    peer: tokio::task::JoinHandle<Report>,
}

pub(crate) struct Finished {
    pub(crate) commands: Vec<(u16, Value)>,
    pub(crate) joined: bool,
    pub(crate) clean: bool,
    pub(crate) errors: Vec<String>,
    pub(crate) sql_hold: bool,
    pub(crate) destination: tempfile::TempDir,
    _source: tempfile::TempDir,
}

impl Harness {
    pub(crate) async fn start(row: Value, scenario: Scenario, quota: u8) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&json!({
                "date":row,"mainquest":{"dry_run":true,"max_claim":24},
            }))
            .unwrap(),
        )
        .unwrap();
        // This scenario changes a normal already-imported source through
        // Store::save_task. A later unmanaged missing->present source lock is
        // intentionally refused by production and is covered independently.
        if matches!(scenario, Scenario::Settings) {
            std::fs::write(source.path().join("unattended.lock"), b"").unwrap();
        }
        let store = Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        actor.heartbeat_interval = Duration::from_secs(3600);
        let origin = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        peer.write_all(&frame(
            10302,
            json!({"lev":80,"coin":90000,"gold":100,"red_gold":7}),
        ))
        .await
        .unwrap();
        tokio::time::timeout(WAIT, actor.stream.readable())
            .await
            .unwrap()
            .unwrap();
        actor.drain_scope_input().unwrap();
        let cancel = CancellationToken::new();
        let control = Control {
            source: source.path().join("task_params.json"),
            journal: destination.path().join("free-rewards-v1.sqlite3"),
            store: store.clone(),
            revision: saved.revision,
            cancel: cancel.clone(),
            origin,
            quota,
        };
        let actor = tokio::spawn(actor.run());
        let peer = tokio::spawn(serve(peer, scenario.fault(), control));
        Self {
            source,
            destination,
            store,
            cancel,
            session,
            actor,
            peer,
        }
    }

    pub(crate) fn execution(&self) -> ExecutionAdmission {
        let revision = self.store.snapshot().unwrap().revision;
        ExecutionAdmission::load(
            &self.store,
            revision.as_deref(),
            &self.destination.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap()
    }

    pub(crate) fn session(&self) -> Session {
        Session {
            messages: self.session.messages.clone(),
            stop: self.session.stop.clone(),
            connected: self.session.connected.clone(),
            activity_epoch: self.session.activity_epoch.clone(),
            inventory_epoch: self.session.inventory_epoch.clone(),
            clock_sequence: self.session.clock_sequence.clone(),
            role_sequence: self.session.role_sequence.clone(),
            session_nonce: self.session.session_nonce,
            diagnostic: self.session.diagnostic.clone(),
        }
    }

    pub(crate) async fn finish(self) -> Finished {
        let (report, joined) = finish(&self.session, self.actor, self.peer).await;
        Finished {
            commands: report.commands,
            joined,
            clean: report.clean,
            errors: report.errors,
            sql_hold: report.sql_hold,
            destination: self.destination,
            _source: self.source,
        }
    }
}
