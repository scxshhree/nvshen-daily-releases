use super::*;

impl LoginService {
    pub async fn query_activities(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
        force: bool,
    ) -> Result<crate::activities::Snapshot, String> {
        self.query_activities_scoped(generation, rid, server_id, force)
            .await
            .map(|(snapshot, _)| snapshot)
    }

    pub async fn query_activities_scoped(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
        force: bool,
    ) -> Result<(crate::activities::Snapshot, Channel), String> {
        if !force {
            let context = self
                .context
                .try_lock()
                .map_err(|_| "另一个操作尚未结束，活动预取已延后")?;
            if let Some(context) = context.as_ref().filter(|c| c.generation == generation) {
                if let (Some(role), Some(session), Some(cache)) =
                    (&context.selected, &context.session, &context.activities)
                {
                    if role.rid == rid
                        && role.server_id == server_id
                        && session.is_connected()
                        && cache.current(generation, role, session.activity_epoch())
                    {
                        return Ok((cache.snapshot.clone(), context.channel));
                    }
                }
            }
        }
        let operation = self.begin_page()?;
        let result = async {
            let mut context = tokio::select! {
                biased;
                _ = operation.cancel.cancelled() => return Err("已停止活动目录读取".into()),
                guard = self.context.lock() => guard,
            };
            self.active(&operation)?;
            let context = context
                .as_mut()
                .filter(|c| c.generation == generation)
                .ok_or("活动连接已变化，请刷新当前角色")?;
            let role = context
                .selected
                .as_ref()
                .filter(|r| r.rid == rid && r.server_id == server_id)
                .cloned()
                .ok_or("活动角色身份不符")?;
            if context.role_lease.is_none()
                || !context.session.as_ref().is_some_and(Session::is_connected)
            {
                return Err("活动连接不可用，未自动登录".into());
            }
            context.activities = None;
            self.check_policy(&operation).await?;
            self.license
                .lock()
                .await
                .check(&context.account, &role, chrono::Utc::now().timestamp())
                .map_err(|e| e.to_string())?;
            self.phase("loadingActivities");
            let value = crate::activities::snapshot(
                context.session.as_ref().unwrap(),
                role,
                generation,
                &operation.cancel,
            )
            .await?;
            self.active(&operation)?;
            let entries: std::collections::HashMap<_, _> = value
                .activities
                .iter()
                .map(|event| (event.bid, event))
                .collect();
            context.activity_details.retain(|bid, cache| {
                entries
                    .get(bid)
                    .is_some_and(|event| cache.current(event, generation, &value.role, value.epoch))
            });
            context.activities = Some(crate::activities::Cache::new(value.clone()));
            Ok((value, context.channel))
        }
        .await;
        self.finish(&operation);
        result
    }

    pub async fn query_activity_detail(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
        bid: u32,
        force: bool,
    ) -> Result<crate::activities::details::Snapshot, String> {
        let operation = self.begin_page()?;
        let result = async {
            let mut context = tokio::select! {
                biased;
                _ = operation.cancel.cancelled() => return Err("已停止活动详情读取".into()),
                guard = self.context.lock() => guard,
            };
            self.active(&operation)?;
            let context = context
                .as_mut()
                .filter(|c| c.generation == generation)
                .ok_or("活动详情连接已变化，请刷新当前角色")?;
            let role = context
                .selected
                .as_ref()
                .filter(|r| r.rid == rid && r.server_id == server_id)
                .cloned()
                .ok_or("活动详情角色身份不符")?;
            let session = context
                .session
                .as_ref()
                .filter(|s| s.is_connected())
                .ok_or("活动详情连接不可用")?;
            let catalog = context
                .activities
                .as_ref()
                .filter(|cache| cache.current(generation, &role, session.activity_epoch()))
                .ok_or("活动目录已失效，请先重新发现")?;
            let mut event = catalog
                .snapshot
                .activities
                .iter()
                .find(|row| row.bid == bid)
                .cloned()
                .ok_or("活动不在当前目录中")?;
            if !force {
                if let Some(cache) = context.activity_details.get(&bid).filter(|cache| {
                    cache.current(&event, generation, &role, session.activity_epoch())
                }) {
                    return Ok(cache.value());
                }
            }
            if crate::activities::details::route(&event)
                == crate::activities::details::Route::Unavailable
            {
                return Err("此活动使用独立界面，详情尚未迁移".into());
            }
            context.activity_details.remove(&bid);
            self.check_policy(&operation).await?;
            self.license
                .lock()
                .await
                .check(&context.account, &role, chrono::Utc::now().timestamp())
                .map_err(|e| e.to_string())?;
            if !catalog.current(generation, &role, session.activity_epoch()) {
                return Err("活动目录在准备期间已失效，请重新发现".into());
            }
            let catalog_epoch = catalog.snapshot.epoch;
            let now = catalog.server_now();
            if event.remaining_seconds > 0 {
                event.remaining_seconds = event
                    .remaining_seconds
                    .saturating_sub(now.saturating_sub(catalog.snapshot.server_time));
                if event.remaining_seconds == 0 {
                    return Err("当前活动已结束，请重新发现".into());
                }
            }
            self.phase("loadingActivityDetail");
            let snapshot = crate::activities::details::query(
                session,
                role,
                generation,
                event,
                now,
                catalog_epoch,
                &catalog.snapshot,
                context.channel,
                &operation.cancel,
            )
            .await?;
            self.active(&operation)?;
            context.activity_details.insert(
                bid,
                crate::activities::details::Cache::new(snapshot.clone()),
            );
            Ok(snapshot)
        }
        .await;
        self.finish(&operation);
        result
    }
}
