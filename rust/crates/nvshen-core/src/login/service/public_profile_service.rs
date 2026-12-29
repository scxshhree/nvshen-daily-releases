//! Published target inspection uses the same saved foreground Context and read-only Session.
use super::*;
use crate::public_profile::{
    self as profile, native::Port, Catalog, Current, Detail, PartnerQuery, Profile, Query, Search,
    SearchQuery, ServerOption,
};
enum Action {
    Catalog,
    Profile(profile::Target),
    Partner(profile::Target, u32),
    Search(SearchQuery),
    Shop(crate::shop_catalog::ShopKind),
}
enum Output {
    Catalog(Catalog),
    Profile(Profile),
    Detail(Detail),
    Search(Search),
    Shop(crate::shop_catalog::Snapshot),
}
struct Finish<'a> {
    service: &'a LoginService,
    operation: &'a Operation,
}
impl Drop for Finish<'_> {
    fn drop(&mut self) {
        self.service.finish(self.operation);
    }
}
impl LoginService {
    pub async fn query_shop_catalog(
        &self, query: crate::shop_catalog::Query,
    ) -> Result<crate::shop_catalog::Snapshot, String> {
        match Box::pin(self.public_profile_run(query.current, Action::Shop(query.shop))).await? {
            Output::Shop(snapshot) => Ok(snapshot),
            _ => Err(profile::bad()),
        }
    }
    pub async fn public_profile_catalog(&self, current: Current) -> Result<Catalog, String> {
        match Box::pin(self.public_profile_run(current, Action::Catalog)).await? {
            Output::Catalog(v) => Ok(v),
            _ => Err(profile::bad()),
        }
    }
    pub async fn query_public_profile(&self, query: Query) -> Result<Profile, String> {
        match Box::pin(self.public_profile_run(query.current, Action::Profile(query.target)))
            .await?
        {
            Output::Profile(v) => Ok(v),
            _ => Err(profile::bad()),
        }
    }
    pub async fn query_public_partner(&self, query: PartnerQuery) -> Result<Detail, String> {
        match Box::pin(self.public_profile_run(
            query.query.current,
            Action::Partner(query.query.target, query.partner_id),
        ))
        .await?
        {
            Output::Detail(v) => Ok(v),
            _ => Err(profile::bad()),
        }
    }
    pub async fn search_public_nickname(&self, query: SearchQuery) -> Result<Search, String> {
        match Box::pin(self.public_profile_run(query.current.clone(), Action::Search(query)))
            .await?
        {
            Output::Search(v) => Ok(v),
            _ => Err(profile::bad()),
        }
    }
    async fn public_profile_run(&self, current: Current, action: Action) -> Result<Output, String> {
        let operation = self.begin_page()?;
        let _finish = Finish {
            service: self,
            operation: &operation,
        };
        self.active(&operation)?;
        let held = self.context.lock().await;
        let context = held
            .as_ref()
            .filter(|c| c.generation == current.generation)
            .ok_or("公开查询所属连接已变化")?;
        let role = context
            .selected
            .as_ref()
            .filter(|r| r.rid == current.rid && r.server_id == current.server_id)
            .ok_or("公开查询所属角色不符")?;
        let session = context
            .session
            .as_ref()
            .filter(|s| s.is_connected())
            .ok_or("公开查询原连接已结束")?;
        let account = context
            .account_guard
            .as_ref()
            .ok_or("公开查询需要原始已保存账号")?;
        account
            .require_original(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        let source = account
            .recruit_source_custody(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        let account_lease = context
            ._account_lease
            .dispatch_account_witness(&context.account, context.channel)?;
        let role_lease = context
            .role_lease
            .as_ref()
            .ok_or("公开查询原角色锁缺失")?
            .dispatch_role_witness(role.rid, &role.server_id)?;
        let check = || -> Result<(), String> {
            self.active(&operation)?;
            account
                .require_original(&context.account, context.channel.id(), role)
                .map_err(|e| e.to_string())?;
            account.recheck().map_err(|e| e.to_string())?;
            source.check_current()?;
            account_lease.recheck()?;
            role_lease.recheck()?;
            Ok(())
        };
        check()?;
        self.check_policy(&operation).await?;
        self.license
            .lock()
            .await
            .check(&context.account, role, chrono::Utc::now().timestamp())
            .map_err(|e| e.to_string())?;
        check()?;
        let port = Port::new(
            session,
            &current,
            &check,
            operation.cancel.clone(),
            &role.name,
        )?;
        port.identity().await?;
        self.phase("loadingPublicProfile");
        let output = match action {
            Action::Shop(shop) => Output::Shop(crate::shop_catalog::query(&port, shop).await?),
            Action::Catalog => {
                let mut servers = context
                    .directory
                    .servers
                    .values()
                    .map(|s| ServerOption {
                        id: s.id.clone(),
                        name: s.name.clone(),
                    })
                    .collect::<Vec<_>>();
                if !servers.iter().any(|s| s.id == role.server_id) {
                    servers.push(ServerOption {
                        id: role.server_id.clone(),
                        name: role.server_id.clone(),
                    });
                }
                Output::Catalog(Catalog {
                    current: current.clone(),
                    channel: context.channel.id().into(),
                    servers,
                })
            }
            Action::Profile(target) => Output::Profile(port.profile(&target).await?),
            Action::Partner(target, id) => Output::Detail(port.partner(&target, id).await?),
            Action::Search(query) => Output::Search(port.search(&query).await?),
        };
        check()?;
        Ok(output)
    }
}
