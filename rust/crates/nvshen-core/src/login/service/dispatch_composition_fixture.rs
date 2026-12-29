use super::*;
use crate::login::{
    directory::{Directory, IdentityMode},
    gateway::{Discovery, Role},
    lease::Lease,
    recovery::Recovery,
    Channel, Credentials,
};
use std::collections::BTreeMap;

fn policy_fixture(role: &Role, denied: bool) -> crate::login::auth::scripted::Transport {
    use crate::login::auth::scripted;
    let policy="https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json";
    let mut license = reqwest::Url::parse("https://docs.qq.com/dop-api/opendoc").unwrap();
    license.query_pairs_mut().extend_pairs([
        ("u", ""),
        ("id", "DT0pmaG1pUVJqcmNy"),
        ("normal", "1"),
        ("outformat", "1"),
        ("noEscape", "1"),
        ("commandsFormat", "1"),
        ("doc_chunk_version", "3"),
        ("preview_token", ""),
        ("doc_chunk_flag", "1"),
        ("callback", "cb"),
        ("xsrf", ""),
    ]);
    scripted::Transport::new(vec![
        scripted::Response {
            url: policy.into(),
            status: 200,
            body: include_str!("../../../../../data/published-update-policy.json").into(),
        },
        scripted::Response {
            url: license.to_string(),
            status: 200,
            body: json!({"enabled":true,"allow":[[role.rid,role.server_id]],
                    "deny":if denied {json!([[role.rid,role.server_id]])}else{json!([])},
                    "expire":"","unknown_policy":"reject","deny_policy":"reject"})
            .to_string(),
        },
    ])
}
impl LoginService {
    pub(crate) async fn recovery_multi_fixture(
        held: Vec<(Session, std::path::PathBuf, Lease, Lease)>,
        request: crate::batch::Request,
        store: crate::care::runtime_store::Store,
    ) -> crate::batch::Snapshot {
        assert_eq!(held.len(), request.accounts.len());
        let mut services = Vec::new();
        let mut transports = Vec::new();
        for ((session, root, account, selected), (summary, login)) in
            held.into_iter().zip(request.accounts.iter())
        {
            let binding = login.binding.as_ref().unwrap();
            let role = Role {
                rid: binding.rid,
                server_id: binding.server_id.clone(),
                name: binding.name.clone(),
                level: 80,
            };
            let http = policy_fixture(&role, false);
            let mut service = LoginService::with_lease_root(root).unwrap();
            service.client = crate::login::auth::AuthClient::with_scripted(http.clone()).unwrap();
            service.generation.store(7, Ordering::SeqCst);
            *service.context.lock().await = Some(Context {
                credentials: Credentials::new(
                    "1".into(),
                    "fixture-code".into(),
                    "fixture-token".into(),
                    false,
                )
                .unwrap(),
                account: login.account.clone(),
                password: login.password.clone(),
                channel: login.channel,
                account_guard: request.accounts.guard_for(&summary.id).unwrap(),
                directory: Directory {
                    servers: BTreeMap::new(),
                    origin: "http://127.0.0.1".into(),
                    salt: zeroize::Zeroizing::new("fixture-salt".into()),
                    identity_mode: IdentityMode::MappedIdentity,
                },
                discovery: Discovery::scripted_role(role.clone()),
                session: Some(session),
                selected: Some(role),
                assets: None,
                activities: None,
                activity_details: Default::default(),
                generation: 7,
                _account_lease: account,
                role_lease: Some(selected),
                recovery: Recovery::default(),
            });
            services.push(service);
            transports.push(http);
        }
        let controller = crate::batch::Controller::connected_maintenance_fixtures(services);
        controller.start_read_recovery(request, store).unwrap();
        let state = tokio::time::timeout(std::time::Duration::from_secs(90), async {
            loop {
                let state = controller.snapshot().await;
                if !state.active {
                    break state;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(transports.iter().all(|http| http.completed().0 == 0));
        state
    }
    pub(crate) async fn dispatch_recovery_fixture(
        session: Session,
        original: crate::economic_callers::ExecutionAdmission,
        role: Role,
        root: &std::path::Path,
        account: Lease,
        selected: Lease,
        prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
    ) -> (
        Session,
        Result<crate::care::runtime_store::recovery::ReadResult, String>,
    ) {
        let http = policy_fixture(&role, false);
        let mut service = LoginService::with_lease_root(root.to_owned()).unwrap();
        service.client = crate::login::auth::AuthClient::with_scripted(http.clone()).unwrap();
        service.generation.store(7, Ordering::SeqCst);
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "fixture-code".into(),
                "fixture-token".into(),
                false,
            )
            .unwrap(),
            account: zeroize::Zeroizing::new("account".into()),
            password: zeroize::Zeroizing::new("fixture-password".into()),
            channel: Channel::Gjx,
            account_guard: prepared.account_guard().cloned(),
            directory: Directory {
                servers: BTreeMap::new(),
                origin: "http://127.0.0.1".into(),
                salt: zeroize::Zeroizing::new("fixture-salt".into()),
                identity_mode: IdentityMode::MappedIdentity,
            },
            discovery: Discovery::scripted_role(role.clone()),
            session: Some(session),
            selected: Some(role),
            assets: None,
            activities: None,
            activity_details: Default::default(),
            generation: 7,
            _account_lease: account,
            role_lease: Some(selected),
            recovery: Recovery::default(),
        });
        let result = service
            .recover_maintenance_read(7, original, prepared)
            .await;
        assert!(service.operation.lock().unwrap().is_none());
        let session = service
            .context
            .lock()
            .await
            .as_mut()
            .unwrap()
            .session
            .take()
            .unwrap();
        (session, result)
    }
    pub(crate) async fn dispatch_public_fixture(
        session: Session,
        original: crate::economic_callers::ExecutionAdmission,
        role: Role,
        root: &std::path::Path,
        account: Lease,
        selected: Lease,
        keys: Vec<String>,
    ) -> (Session, Result<crate::tasks::Batch, String>) {
        use crate::login::auth::AuthClient;
        let http = policy_fixture(&role, false);
        let mut service = LoginService::with_lease_root(root.to_owned()).unwrap();
        service.client = AuthClient::with_scripted(http.clone()).unwrap();
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "fixture-code".into(),
                "fixture-token".into(),
                false,
            )
            .unwrap(),
            account: zeroize::Zeroizing::new("account".into()),
            password: zeroize::Zeroizing::new("fixture-password".into()),
            channel: Channel::Gjx,
            account_guard: None,
            directory: Directory {
                servers: BTreeMap::new(),
                origin: "http://127.0.0.1".into(),
                salt: zeroize::Zeroizing::new("fixture-salt".into()),
                identity_mode: IdentityMode::MappedIdentity,
            },
            discovery: Discovery::scripted_role(role.clone()),
            session: Some(session),
            selected: Some(role.clone()),
            assets: None,
            activities: None,
            activity_details: Default::default(),
            generation: 7,
            _account_lease: account,
            role_lease: Some(selected),
            recovery: Recovery::default(),
        });
        assert!(service
            .run_tasks(
                keys.clone(),
                7,
                role.rid,
                role.server_id.clone(),
                original.reward_admission().clone()
            )
            .await
            .is_err());
        let result = service
            .run_admitted_tasks(keys, 7, role.rid, role.server_id, original)
            .await;
        assert!(service.operation.lock().unwrap().is_none());
        if result.is_ok() {
            assert_eq!(http.completed().0, 0);
        }
        let session = service
            .context
            .lock()
            .await
            .as_mut()
            .unwrap()
            .session
            .take()
            .unwrap();
        (session, result)
    }

    pub(crate) async fn maintenance_batch_fixture(
        session: Session,
        root: &std::path::Path,
        account: Lease,
        selected: Lease,
        request: crate::batch::Request,
        store: crate::care::runtime_store::Store,
        plan: Option<&crate::care::planner::Plan>,
        denied: bool,
    ) -> crate::batch::Snapshot {
        let binding = request.accounts[0].0.primary_role.as_ref().unwrap();
        let role = Role {
            rid: binding.rid,
            server_id: binding.server_id.clone(),
            name: binding.name.clone(),
            level: 80,
        };
        let http = policy_fixture(&role, denied);
        let mut service = LoginService::with_lease_root(root.to_owned()).unwrap();
        service.client = crate::login::auth::AuthClient::with_scripted(http.clone()).unwrap();
        service.generation.store(7, Ordering::SeqCst);
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "fixture-code".into(),
                "fixture-token".into(),
                false,
            )
            .unwrap(),
            account: request.accounts[0].1.account.clone(),
            password: request.accounts[0].1.password.clone(),
            channel: Channel::Gjx,
            account_guard: request.accounts.guard_for(&request.accounts[0].0.id).unwrap(),
            directory: Directory {
                servers: BTreeMap::new(),
                origin: "http://127.0.0.1".into(),
                salt: zeroize::Zeroizing::new("fixture-salt".into()),
                identity_mode: IdentityMode::MappedIdentity,
            },
            discovery: Discovery::scripted_role(role.clone()),
            session: Some(session),
            selected: Some(role),
            assets: None,
            activities: None,
            activity_details: Default::default(),
            generation: 7,
            _account_lease: account,
            role_lease: Some(selected),
            recovery: Recovery::default(),
        });
        let controller = crate::batch::Controller::connected_maintenance_fixture(service);
        if let Some(plan) = plan {
            controller.start_maintenance(request, store, plan).unwrap();
        } else {
            controller.start_read_recovery(request, store).unwrap();
        }
        let state = tokio::time::timeout(std::time::Duration::from_secs(90), async {
            loop {
                let state = controller.snapshot().await;
                if !state.active {
                    break state;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(http.completed().0, 0);
        state
    }

    pub(crate) async fn dispatch_composition_fixture(
        session: Session,
        original: crate::economic_callers::ExecutionAdmission,
        role: Role,
        root: &std::path::Path,
        account: Lease,
        selected: Lease,
        entry: Entry,
        prepared: Option<Box<crate::economic_callers::dispatch_plan::read_admission::PreparedRead>>,
        account_guard: Option<crate::accounts::AccountGuard>,
    ) -> (Session, DispatchRun) {
        let service = LoginService::with_lease_root(root.to_owned()).unwrap();
        let operation = service.begin().unwrap();
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "fixture-code".into(),
                "fixture-token".into(),
                false,
            )
            .unwrap(),
            account: zeroize::Zeroizing::new("account".into()),
            password: zeroize::Zeroizing::new("fixture-password".into()),
            channel: Channel::Gjx,
            account_guard,
            directory: Directory {
                servers: BTreeMap::new(),
                origin: "http://127.0.0.1".into(),
                salt: zeroize::Zeroizing::new("fixture-salt".into()),
                identity_mode: IdentityMode::MappedIdentity,
            },
            discovery: Discovery::scripted_role(role.clone()),
            session: Some(session),
            selected: Some(role),
            assets: None,
            activities: None,
            activity_details: Default::default(),
            generation: operation.generation,
            _account_lease: account,
            role_lease: Some(selected),
            recovery: Recovery::default(),
        });
        let mut guard = service.context.lock().await;
        let context = guard.as_mut().unwrap();
        let future = service
            .run_dispatch_prepared_in_context(context, &operation, &original, entry, prepared);
        let report = Box::pin(future).await;
        service.finish(&operation);
        let session = context.session.take().unwrap();
        (session, report)
    }
}

impl LoginService{
    pub(crate) async fn dispatch_joint_complete_v8_fixture(session:Session,original:crate::economic_callers::ExecutionAdmission,role:Role,root:&std::path::Path,account:Lease,selected:Lease,account_guard:crate::accounts::AccountGuard,owner:std::sync::Arc<crate::care::runtime_store::daily190::DailyRole190>,unknown:bool)
        ->(Session,(Result<CompleteDailyStepRun,String>,Option<Result<CompleteDailyStepRun,String>>)){
        let http=policy_fixture(&role,false);let mut service=LoginService::with_lease_root(root.to_owned()).unwrap();service.client=crate::login::auth::AuthClient::with_scripted(http.clone()).unwrap();service.generation.store(7,Ordering::SeqCst);
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "fixture-code".into(),
                "fixture-token".into(),
                false,
            )
            .unwrap(),
            account: zeroize::Zeroizing::new("account".into()),
            password: zeroize::Zeroizing::new("fixture-password".into()),
            channel: Channel::Gjx,
            account_guard:Some(account_guard),
            directory: Directory {
                servers: BTreeMap::new(),
                origin: "http://127.0.0.1".into(),
                salt: zeroize::Zeroizing::new("fixture-salt".into()),
                identity_mode: IdentityMode::MappedIdentity,
            },
            discovery: Discovery::scripted_role(role.clone()),
            session: Some(session),
            selected: Some(role),
            assets: None,
            activities: None,
            activity_details: Default::default(),
            generation:7,
            _account_lease: account,
            role_lease: Some(selected),
            recovery: Recovery::default(),
        });

        let dispatch=service.run_daily_complete_step_v8(7,original.clone(),owner.clone(),"dispatch".into()).await;
        let dispatch_state=dispatch.as_ref().map(|run|format!("kind={:?}; done={}; pending={}; detail={}",run.summary.kind,run.summary.done,run.pending,run.summary.detail)).unwrap_or_else(|reason|format!("ERROR {reason}"));
        eprintln!("JOINT_CY dispatch={dispatch_state}");
        let hangji=if !unknown{Some(service.run_daily_complete_step_v8(7,original,owner,"hangji".into()).await)}else{None};
        let hangji_state=hangji.as_ref().map(|result|result.as_ref().map(|run|format!("kind={:?}; done={}; pending={}; detail={}",run.summary.kind,run.summary.done,run.pending,run.summary.detail)).unwrap_or_else(|reason|format!("ERROR {reason}")));
        eprintln!("JOINT_CY hangji={hangji_state:?}; http={:?}",http.completed());
        assert_eq!(http.completed().0,0);let session=service.context.lock().await.as_mut().unwrap().session.take().unwrap();(session,(dispatch,hangji))
    }
}
impl LoginService{
    pub(crate) async fn standalone_hangji_complete_v8_fixture(session:Session,original:crate::economic_callers::ExecutionAdmission,role:Role,root:&std::path::Path,account:Lease,selected:Lease,account_guard:crate::accounts::AccountGuard,owner:std::sync::Arc<crate::care::runtime_store::daily190::DailyRole190>)
        ->(Session,Result<CompleteDailyStepRun,String>){
        let http=policy_fixture(&role,false);let mut service=LoginService::with_lease_root(root.to_owned()).unwrap();service.client=crate::login::auth::AuthClient::with_scripted(http.clone()).unwrap();service.generation.store(7,Ordering::SeqCst);
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "fixture-code".into(),
                "fixture-token".into(),
                false,
            )
            .unwrap(),
            account: zeroize::Zeroizing::new("account".into()),
            password: zeroize::Zeroizing::new("fixture-password".into()),
            channel: Channel::Gjx,
            account_guard:Some(account_guard),
            directory: Directory {
                servers: BTreeMap::new(),
                origin: "http://127.0.0.1".into(),
                salt: zeroize::Zeroizing::new("fixture-salt".into()),
                identity_mode: IdentityMode::MappedIdentity,
            },
            discovery: Discovery::scripted_role(role.clone()),
            session: Some(session),
            selected: Some(role),
            assets: None,
            activities: None,
            activity_details: Default::default(),
            generation:7,
            _account_lease: account,
            role_lease: Some(selected),
            recovery: Recovery::default(),
        });

        let hangji=service.run_daily_complete_step_v8(7,original,owner,"hangji".into()).await;
        assert_eq!(http.completed().0,0);let session=service.context.lock().await.as_mut().unwrap().session.take().unwrap();(session,hangji)
    }
}

impl LoginService{
    pub(crate) async fn idle_confirm_wait_complete_v8_fixture(session:Session,original:crate::economic_callers::ExecutionAdmission,role:Role,root:&std::path::Path,account:Lease,selected:Lease,account_guard:crate::accounts::AccountGuard,owner:std::sync::Arc<crate::care::runtime_store::daily190::DailyRole190>,key:&str)
        ->(Session,(Result<CompleteDailyStepRun,String>,Result<CompleteDailyStepRun,String>)){
        let http=policy_fixture(&role,false);http.repeat_first_pending_for_fixture(1);let mut service=LoginService::with_lease_root(root.to_owned()).unwrap();service.client=crate::login::auth::AuthClient::with_scripted(http.clone()).unwrap();service.generation.store(7,Ordering::SeqCst);
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "fixture-code".into(),
                "fixture-token".into(),
                false,
            )
            .unwrap(),
            account: zeroize::Zeroizing::new("account".into()),
            password: zeroize::Zeroizing::new("fixture-password".into()),
            channel: Channel::Gjx,
            account_guard:Some(account_guard),
            directory: Directory {
                servers: BTreeMap::new(),
                origin: "http://127.0.0.1".into(),
                salt: zeroize::Zeroizing::new("fixture-salt".into()),
                identity_mode: IdentityMode::MappedIdentity,
            },
            discovery: Discovery::scripted_role(role.clone()),
            session: Some(session),
            selected: Some(role),
            assets: None,
            activities: None,
            activity_details: Default::default(),
            generation:7,
            _account_lease: account,
            role_lease: Some(selected),
            recovery: Recovery::default(),
        });

        assert!(["dispatch","hangji"].contains(&key));
        let first=service.run_daily_complete_step_v8(7,original.clone(),owner.clone(),key.into()).await;
        // Retry through the same real service, saved account, reservation and role
        // owner. No fresh Step, receipt or Session is constructed for the retry.
        let retry=service.run_daily_complete_step_v8(7,original,owner,key.into()).await;
        let first_state=match &first{Ok(run)=>format!("kind={:?}; done={}; pending={}; detail={}",run.summary.kind,run.summary.done,run.pending,run.summary.detail),Err(reason)=>format!("Err: {reason}")};
        let retry_state=match &retry{Ok(run)=>format!("kind={:?}; done={}; pending={}; detail={}",run.summary.kind,run.summary.done,run.pending,run.summary.detail),Err(reason)=>format!("Err: {reason}")};
        eprintln!("IDLE_CONFIRM_CX key={key}; first={first_state}; retry={retry_state}; http={:?}",http.completed());
        assert_eq!(http.completed().0,0);let session=service.context.lock().await.as_mut().unwrap().session.take().unwrap();(session,(first,retry))
    }
}

