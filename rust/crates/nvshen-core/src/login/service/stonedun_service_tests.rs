//! Real LoginService Context fixture; all HTTP policy reads are scripted locally.
use super::*;
use crate::login::{
    auth::{scripted, AuthClient},
    directory::{Directory, IdentityMode},
    gateway::{Discovery, Role},
    lease::Lease,
    recovery::Recovery,
    Channel, Credentials,
};
use std::collections::BTreeMap;

fn policy_fixture(role: &Role) -> scripted::Transport {
    let mut license = reqwest::Url::parse("https://docs.qq.com/dop-api/opendoc").unwrap();
    license.query_pairs_mut().extend_pairs([
        ("u",""),("id","DT0pmaG1pUVJqcmNy"),("normal","1"),("outformat","1"),
        ("noEscape","1"),("commandsFormat","1"),("doc_chunk_version","3"),
        ("preview_token",""),("doc_chunk_flag","1"),("callback","cb"),("xsrf",""),
    ]);
    scripted::Transport::new(vec![
        scripted::Response {
            url:"https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json".into(),
            status:200,
            body:include_str!("../../../../../data/published-update-policy.json").into(),
        },
        scripted::Response {
            url:license.to_string(), status:200,
            body:serde_json::json!({
                "enabled":true,"allow":[[role.rid,role.server_id]],"deny":[],
                "expire":"","unknown_policy":"reject","deny_policy":"reject",
            }).to_string(),
        },
    ])
}

impl LoginService {
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn stonedun_public_context_fixture(
        session: Session, execution: ExecutionAdmission,
        guard: crate::accounts::AccountGuard, root: &std::path::Path,
        account_lease: Lease, role_lease: Lease, with_guard: bool,
        keys: Vec<String>,
    ) -> (Session, Result<crate::tasks::Batch,String>) {
        let role=Role { rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80 };
        let http=policy_fixture(&role);
        let mut service=LoginService::with_lease_root(root.into()).unwrap();
        service.client=AuthClient::with_scripted(http.clone()).unwrap();
        *service.context.lock().await=Some(Context {
            credentials:Credentials::new(
                "1".into(),"fixture-code".into(),"fixture-token".into(),false,
            ).unwrap(),
            account:zeroize::Zeroizing::new("executor11".into()),
            password:zeroize::Zeroizing::new("executor11-temporary-secret".into()),
            channel:Channel::Gjx,
            account_guard:with_guard.then_some(guard),
            directory:Directory {
                servers:BTreeMap::new(),origin:"http://127.0.0.1".into(),
                salt:zeroize::Zeroizing::new("fixture-salt".into()),
                identity_mode:IdentityMode::MappedIdentity,
            },
            discovery:Discovery::scripted_role(role.clone()),
            session:Some(session),selected:Some(role.clone()),
            assets:None,activities:None,activity_details:Default::default(),
            generation:7,_account_lease:account_lease,role_lease:Some(role_lease),
            recovery:Recovery::default(),
        });
        assert!(service.run_tasks(
            keys.clone(),7,role.rid,role.server_id.clone(),execution.reward_admission().clone(),
        ).await.is_err());
        let result=service.run_admitted_tasks(keys,7,role.rid,role.server_id,execution).await;
        assert!(service.operation.lock().unwrap().is_none());
        let session=service.context.lock().await.as_mut().unwrap().session.take().unwrap();
        if with_guard { assert_eq!(http.completed().0,0); }
        (session,result)
    }
}

#[test]
fn invocation13_public_summary_failure_has_no_success_or_authority_fallback() {
    let run=StonedunTaskRun::failed("Original source changed".into());
    assert_eq!(run.summary.kind,Kind::Failed);
    assert_eq!(run.summary.done,0);
    assert!(run.halt && run.incomplete);
    assert_eq!(run.summary.task,"stonedun");
}

#[test]
fn invocation13_reward_only_entry_rejects_original_daily_dungeons() {
    assert!(super::super::require_reward_only(&["stonedun".into()]).is_err());
    assert!(crate::tasks::RewardOptions::from_saved(
        "stonedun",&serde_json::json!({"dry_run":false}),
    ).is_err());
}
