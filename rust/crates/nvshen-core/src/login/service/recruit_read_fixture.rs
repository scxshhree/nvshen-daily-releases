//! Real local LoginService Context/Operation; no network-auth factory or fake live flag.
use super::*;
use crate::{
    login::{
        directory::{Directory, IdentityMode},
        gateway::Discovery,
        lease::Lease,
        recovery::Recovery,
        Channel, Credentials,
    },
    transport::recruit_native_read::RecruitBefore,
};
use std::{collections::BTreeMap, path::Path};

pub(crate) struct Authority {
    service: Arc<LoginService>,
    operation: Arc<Operation>,
    execution: ExecutionAdmission,
    scope: RunScope,
    clock: NativeTime,
    constraints: Constraints,
    purpose: Purpose,
}

impl Authority {
    pub(crate) async fn arena315_into_service(self)->(LoginService,ExecutionAdmission,crate::login::auth::scripted::Transport) {
        self.service.finish(&self.operation);
        let mut service=match Arc::try_unwrap(self.service) {Ok(service)=>service,
            Err(_)=>panic!("public arena fixture must keep the one original LoginService")};
        let role=service.context.lock().await.as_ref().unwrap().selected.clone().unwrap();
        let http=super::super::recruit_service180::fixture180::install_roles315(&mut service,
            serde_json::json!([[role.rid,role.server_id]]));
        (service,self.execution,http)
    }
    pub(crate) async fn festivalclaim_fixture_account(self,root:&Path,account:&str)->Self{
        {let mut held=self.service.context.lock().await;let context=held.as_mut().unwrap();let role=context.selected.as_ref().unwrap();
            context.account_guard.as_ref().unwrap().require_original(account,context.channel.id(),role).unwrap();
            let lease=Lease::account(root,account,context.channel).unwrap();context._account_lease=lease;context.account=Zeroizing::new(account.into());}
        self
    }
    pub(crate) async fn guildboss(&self,cancel:&CancellationToken)->Result<crate::transport::guildboss::Report,crate::transport::Error> {
        let held=self.service.context.lock().await;let context=held.as_ref().unwrap();
        let admission=self.service.bind_guildboss(context,&self.operation,&self.execution,&self.scope,&self.clock,&self.constraints)
            .map_err(|_|crate::transport::Error {cause:Cause::ScopeChanged,outcome:crate::transport::Outcome::NotSent})?;
        context.session.as_ref().unwrap().run_guildboss(admission,cancel).await
    }
    pub(crate) async fn arena235(&self,cancel:&CancellationToken)->Result<crate::transport::arena235::Report235,crate::transport::Error> {
        let held=self.service.context.lock().await;let context=held.as_ref().unwrap();
        let admission=self.service.bind_arena235(context,&self.operation,&self.execution,&self.scope,&self.clock,&self.constraints)
            .map_err(|_|crate::transport::Error {cause:Cause::ScopeChanged,outcome:crate::transport::Outcome::NotSent})?;
        context.session.as_ref().unwrap().run_arena235(admission,cancel).await
    }
    pub(crate) async fn recruit180_public(self,daily:bool)->Result<crate::tasks::Batch,String> {
        self.recruit180_public_keys(daily,vec!["recruit".into()]).await
    }
    pub(crate) async fn recruit180_public_keys(self,daily:bool,keys:Vec<String>)->Result<crate::tasks::Batch,String> {
        let (service,execution,http)=self.recruit180_into_service();
        let result=if daily {service.run_admitted_daily_tasks180(keys,7,7,"ns_300".into(),execution).await}
            else {service.run_admitted_tasks(keys,7,7,"ns_300".into(),execution).await};
        assert!(service.operation.lock().unwrap().is_none());
        let session=service.context.lock().await.as_mut().unwrap().session.take().unwrap();
        session.close().await;
        let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),2);
        result
    }
    pub(crate) fn recruit180_into_service(self)->(LoginService,ExecutionAdmission,crate::login::auth::scripted::Transport) {
        self.service.finish(&self.operation);
        let mut service=match Arc::try_unwrap(self.service) {Ok(service)=>service,
            Err(_)=>panic!("public recruit fixture must keep the one original LoginService")};
        let http=super::super::recruit_service180::fixture180::install(&mut service);
        (service,self.execution,http)
    }
    pub(crate) async fn recruit180_configured(&self,original:Option<ReadAdmission>,cancel:&CancellationToken)
        ->Result<crate::transport::recruit_native_read::action::configured180::InvocationReport180,crate::transport::Error> {
        let held=self.service.context.lock().await;
        let context=held.as_ref().unwrap();
        let admission=match original {Some(original)=>original,None=>self.service.bind_recruit_read_in_context(
            context,&self.operation,&self.execution,&self.scope,&self.clock,&self.constraints,self.purpose)
            .map_err(|_|crate::transport::Error {cause:Cause::ScopeChanged,outcome:crate::transport::Outcome::NotSent})?};
        context.session.as_ref().unwrap().run_recruit_configured180(admission,cancel).await
    }
    pub(crate) async fn recruit111_single(
        &self,original:Option<ReadAdmission>,cancel:&CancellationToken,
    )->Result<crate::transport::recruit_native_read::action::SingleReport,crate::transport::Error> {
        let held=self.service.context.lock().await;
        let context=held.as_ref().unwrap();
        let admission=match original {
            Some(original)=>original,
            None=>self.service.bind_recruit_read_in_context(context,&self.operation,&self.execution,&self.scope,
                &self.clock,&self.constraints,self.purpose).map_err(|_|crate::transport::Error {
                    cause:Cause::ScopeChanged,outcome:crate::transport::Outcome::NotSent})?,
        };
        context.session.as_ref().unwrap().run_recruit_single(admission,cancel).await
    }
    pub(crate) async fn selected(
        root: &Path,
        session: Session,
        scope: RunScope,
        clock: NativeTime,
        constraints: Constraints,
        execution: ExecutionAdmission,
        guard: AccountGuard,
        purpose: Purpose,
    ) -> Self {
        let role = Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        };
        Self::selected_role274(root, session, scope, clock, constraints, execution, guard, purpose, role).await
    }
    pub(crate) async fn selected_role274(
        root: &Path,
        session: Session,
        scope: RunScope,
        clock: NativeTime,
        constraints: Constraints,
        execution: ExecutionAdmission,
        guard: AccountGuard,
        purpose: Purpose,
        role: Role,
    ) -> Self {
        Self::selected_account274(root, session, scope, clock, constraints,
            execution, guard, purpose, role, "recruit71").await
    }
    pub(crate) async fn selected_account274(
        root: &Path,
        session: Session,
        scope: RunScope,
        clock: NativeTime,
        constraints: Constraints,
        execution: ExecutionAdmission,
        guard: AccountGuard,
        purpose: Purpose,
        role: Role,
        account: &str,
    ) -> Self {
        let service = Arc::new(LoginService::with_lease_root(root.into()).unwrap());
        let operation = Arc::new(service.begin().unwrap());
        let account_lease = Lease::account(root, account, Channel::Gjx).unwrap();
        let role_lease = Lease::role(root, role.rid, &role.server_id).unwrap();
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "synthetic-code".into(),
                "synthetic-token".into(),
                false,
            )
            .unwrap(),
            account: Zeroizing::new(account.into()),
            password: Zeroizing::new("synthetic-password".into()),
            channel: Channel::Gjx,
            account_guard: Some(guard),
            directory: Directory {
                servers: BTreeMap::new(),
                origin: "http://127.0.0.1".into(),
                salt: Zeroizing::new("synthetic-salt".into()),
                identity_mode: IdentityMode::MappedIdentity,
            },
            discovery: Discovery::scripted_role(role.clone()),
            session: Some(session),
            selected: Some(role),
            assets: None,
            activities: None,
            activity_details: Default::default(),
            generation: 7,
            _account_lease: account_lease,
            role_lease: Some(role_lease),
            recovery: Recovery::default(),
        });
        Self {
            service,
            operation,
            execution,
            scope,
            clock,
            constraints,
            purpose,
        }
    }
    pub(crate) async fn read(
        &self,
        cancel: &CancellationToken,
    ) -> Result<RecruitBefore, crate::transport::Error> {
        let held = self.service.context.lock().await;
        let context = held.as_ref().unwrap();
        let admission = self
            .service
            .bind_recruit_read_in_context(
                context,
                &self.operation,
                &self.execution,
                &self.scope,
                &self.clock,
                &self.constraints,
                self.purpose,
            )
            .map_err(|_| crate::transport::Error {
                cause: Cause::ScopeChanged,
                outcome: crate::transport::Outcome::NotSent,
            })?;
        //This exact context guard remains held across the actual queued Session call.
        context
            .session
            .as_ref()
            .unwrap()
            .capture_recruit_before(admission, cancel)
            .await
    }
    pub(crate) async fn check(&self, before: &RecruitBefore) -> Result<(), String> {
        let held = self.service.context.lock().await;
        before.check_current(held.as_ref().unwrap().session.as_ref().unwrap())
    }
    pub(crate) async fn read_bound_original(
        &self,
        admission: ReadAdmission,
        cancel: &CancellationToken,
    ) -> Result<RecruitBefore, crate::transport::Error> {
        let held = self.service.context.lock().await;
        let session = held.as_ref().unwrap().session.as_ref().unwrap();
        admission
            .check_session(session)
            .map_err(|_| crate::transport::Error {
                cause: Cause::ScopeChanged,
                outcome: crate::transport::Outcome::NotSent,
            })?;
        session.capture_recruit_before(admission, cancel).await
    }
    pub(crate) async fn retain_acquired_clock_for_next_binding(
        &mut self,
        before: &RecruitBefore,
    ) -> Result<(), String> {
        let held = self.service.context.lock().await;
        let session = held.as_ref().unwrap().session.as_ref().unwrap();
        before.check_current(session)?;
        let acquired = before.original_clock_for_next_fixture_binding();
        acquired
            .server_time_for(
                session,
                crate::run_scope::NativeClockUse::MutationPreparation,
            )
            .map_err(|error| error.to_string())?;
        let continued = acquired
            .clone()
            .continue_from(&self.clock)
            .map_err(|error| error.to_string())?;
        self.clock = continued;
        Ok(())
    }
    pub(crate) fn finish(&self) {
        self.service.finish(&self.operation);
    }
    pub(crate) fn cancel(&self) {
        self.service.cancel();
    }
    pub(crate) fn constraints(&self) -> &Constraints {
        &self.constraints
    }
    pub(crate) async fn queued_original(&self) -> ReadAdmission {
        let held = self.service.context.lock().await;
        self.service
            .bind_recruit_read_in_context(
                held.as_ref().unwrap(),
                &self.operation,
                &self.execution,
                &self.scope,
                &self.clock,
                &self.constraints,
                self.purpose,
            )
            .unwrap()
    }
    pub(crate) async fn connected(&self) -> bool {
        self.service
            .context
            .lock()
            .await
            .as_ref()
            .unwrap()
            .session
            .as_ref()
            .unwrap()
            .is_connected()
    }
    pub(crate) async fn replace_session(&self, session: Session) {
        self.service.context.lock().await.as_mut().unwrap().session = Some(session);
    }
    pub(crate) async fn with_session<T>(&self, inspect: impl FnOnce(&mut Session) -> T) -> T {
        let mut held = self.service.context.lock().await;
        inspect(held.as_mut().unwrap().session.as_mut().unwrap())
    }
    pub(crate) fn finish_hook(&self) -> impl FnOnce() + 'static {
        let service = self.service.clone();
        let operation = self.operation.clone();
        move || service.finish(&operation)
    }
    pub(crate) async fn close(&self) {
        let held = self.service.context.lock().await;
        held.as_ref()
            .unwrap()
            .session
            .as_ref()
            .unwrap()
            .close()
            .await;
    }
    pub(crate) async fn diagnostic(&self) -> Option<crate::transport::CloseDiagnostic> {
        let held = self.service.context.lock().await;
        held.as_ref()
            .unwrap()
            .session
            .as_ref()
            .unwrap()
            .close_diagnostic()
    }
    pub(crate) async fn original_prepare(
        &self,
    ) -> Result<crate::run_scope::SendGuard, crate::transport::Error> {
        let held = self.service.context.lock().await;
        self.scope
            .prepare(
                held.as_ref().unwrap().session.as_ref().unwrap(),
                &self.constraints,
                &self.operation.cancel,
            )
            .await
    }
    pub(crate) async fn original_clock(&self) -> Result<Packet, crate::transport::Error> {
        let held = self.service.context.lock().await;
        held.as_ref()
            .unwrap()
            .session
            .as_ref()
            .unwrap()
            .request(
                crate::codec::Codec::bundled().unwrap(),
                crate::transport::RequestSpec {
                    command: 1199,
                    expected: 1199,
                    effect: crate::transport::Effect::ReadOnly,
                    timeout: std::time::Duration::from_secs(6),
                },
                &serde_json::json!({}),
                &self.operation.cancel,
            )
            .await
    }
    pub(crate) async fn original_ingestion_probe(
        &self,
    ) -> Result<(Packet, u64, Vec<Packet>), crate::transport::Error> {
        let held = self.service.context.lock().await;
        let session = held.as_ref().unwrap().session.as_ref().unwrap();
        let response = session
            .request(
                crate::codec::Codec::bundled().unwrap(),
                crate::transport::RequestSpec {
                    command: 10905,
                    expected: 10905,
                    effect: crate::transport::Effect::ReadOnly,
                    timeout: std::time::Duration::from_secs(6),
                },
                &serde_json::json!({}),
                &self.operation.cancel,
            )
            .await?;
        let observed = session.cached().await;
        Ok((response, session.native_clock_sequence(), observed))
    }
}

// Test-only: the original selected AccountGuard was captured for this alias
// before any account/source mutation. Change only its actual Context account
// and original account Lease, validating the same saved guard and role.
impl Authority{
    pub(crate) async fn economic_combination_saved_account(self,root:&Path,account:&str)->Self{
        {let mut held=self.service.context.lock().await;let context=held.as_mut().unwrap();
            let role=context.selected.as_ref().unwrap();context.account_guard.as_ref().unwrap().require_original(account,context.channel.id(),role).unwrap();
            context._account_lease=Lease::account(root,account,context.channel).unwrap();context.account=Zeroizing::new(account.into());}
        self
    }
}
