use super::*;

impl LoginService {
    pub async fn activity_detail_state_for_probe(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
        bid: u32,
    ) -> Result<Value, String> {
        if ![991047, 993075, 997031, 993105, 997013, 997015].contains(&bid) {
            return Err("诊断仅限已固定的活动入口".into());
        }
        let operation = self.begin()?;
        let result = async {
            let context = self.context.lock().await;
            let context = context
                .as_ref()
                .filter(|c| c.generation == generation)
                .ok_or("诊断连接已变化")?;
            let role = context
                .selected
                .as_ref()
                .filter(|r| r.rid == rid && r.server_id == server_id)
                .ok_or("诊断角色身份不符")?;
            let session = context
                .session
                .as_ref()
                .filter(|s| s.is_connected())
                .ok_or("诊断连接不可用")?;
            let catalog = context
                .activities
                .as_ref()
                .filter(|c| c.current(generation, role, session.activity_epoch()))
                .ok_or("当前诊断目录已失效")?;
            let event = catalog
                .snapshot
                .activities
                .iter()
                .find(|row| row.bid == bid)
                .ok_or("当前目录没有所选诊断入口")?;
            self.check_policy(&operation).await?;
            self.license
                .lock()
                .await
                .check(&context.account, role, chrono::Utc::now().timestamp())
                .map_err(|e| e.to_string())?;
            let epoch = session.activity_epoch();
            let state =
                crate::activities::details::read_native_state(session, event, &operation.cancel)
                    .await?;
            self.active(&operation)?;
            if !catalog.current(generation, role, session.activity_epoch())
                || epoch != session.activity_epoch()
                || !session.is_connected()
            {
                return Err("诊断目录、批次或连接已变化".into());
            }
            Ok(serde_json::json!({"event":event,"serverTime":catalog.server_now(),"state":state}))
        }
        .await;
        self.finish(&operation);
        result
    }

    pub async fn reconcile_point_for_probe(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
        path: std::path::PathBuf,
    ) -> Result<Value, String> {
        let operation = self.begin()?;
        let result = async {
            let context = self.context.lock().await;
            let context = context
                .as_ref()
                .filter(|c| c.generation == generation)
                .ok_or("核查连接已变化")?;
            let role = context
                .selected
                .as_ref()
                .filter(|r| r.rid == rid && r.server_id == server_id)
                .ok_or("核查角色不符")?;
            let session = context
                .session
                .as_ref()
                .filter(|s| s.is_connected())
                .ok_or("核查连接不可用")?;
            self.check_policy(&operation).await?;
            self.license
                .lock()
                .await
                .check(&context.account, role, chrono::Utc::now().timestamp())
                .map_err(|e| e.to_string())?;
            let identity =
                crate::spending::identity(&context.account, context.channel.id(), rid, &server_id)
                    .map_err(|e| e.to_string())?;
            let journal = crate::receipts::Journal::new(&path);
            let engine =
                crate::free_rewards::Engine::new(session, &journal, &identity, &operation.cancel)?;
            let proof = engine.reconcile_point(role).await?;
            self.active(&operation)?;
            Ok(proof)
        }
        .await;
        self.finish(&operation);
        result
    }

    pub async fn wallet_observation_for_probe(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
    ) -> Result<Value, String> {
        let operation = self.begin()?;
        let result = async {
            let context = self.context.lock().await;
            let context = context
                .as_ref()
                .filter(|context| context.generation == generation && context.role_lease.is_some())
                .ok_or("钱包观测连接已变化")?;
            context
                .selected
                .as_ref()
                .filter(|role| role.rid == rid && role.server_id == server_id)
                .ok_or("钱包观测角色身份不符")?;
            let session = context
                .session
                .as_ref()
                .filter(|session| session.is_connected())
                .ok_or("钱包观测连接不可用")?;
            self.active(&operation)?;
            let first = session
                .wallet_snapshot()
                .await
                .ok_or("当前钱包观测不可用")?;
            let second = session
                .wallet_snapshot()
                .await
                .ok_or("当前钱包观测不可用")?;
            self.active(&operation)?;
            let values = second.values().ok_or("当前连接钱包余额未确认")?;
            let full = values.full_baseline();
            let gold = values.gold().observation();
            let red = values.red_gold().observation();
            let nonce_matches = first.session_nonce() == second.session_nonce();
            let ordered = full.sequence() > 0
                && gold.sequence() >= full.sequence()
                && red.sequence() >= full.sequence()
                && gold.observed_at() >= full.observed_at()
                && red.observed_at() >= full.observed_at();
            let baseline_valid = second
                .last_invalidation()
                .is_none_or(|bad| bad.observation().sequence() < full.sequence());
            Ok(serde_json::json!({
                "passed":nonce_matches && ordered && baseline_valid,
                "sessionNonceStable":nonce_matches,
                "currencyObservationsOrdered":ordered,
                "fullBaselineAfterAnyInvalidation":baseline_valid,
                "fullBaselineSequence":full.sequence(),
                "goldSequence":gold.sequence(),
                "redGoldSequence":red.sequence(),
                "currencyCount":2,
                "walletReadPackets":0,
                "paidRequests":0,
                "source":"retained-current-session-pushes"
            }))
        }
        .await;
        self.finish(&operation);
        result
    }

    pub async fn preview_free_rewards_for_probe(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
    ) -> Result<Vec<crate::free_rewards::ResultSummary>, String> {
        let operation = self.begin()?;
        let result = async {
            let context = self.context.lock().await;
            let context = context
                .as_ref()
                .filter(|c| c.generation == generation)
                .ok_or("预览连接已变化")?;
            let role = context
                .selected
                .as_ref()
                .filter(|r| r.rid == rid && r.server_id == server_id)
                .ok_or("预览角色身份不符")?;
            let session = context
                .session
                .as_ref()
                .filter(|s| s.is_connected())
                .ok_or("预览连接不可用")?;
            self.check_policy(&operation).await?;
            self.license
                .lock()
                .await
                .check(&context.account, role, chrono::Utc::now().timestamp())
                .map_err(|e| e.to_string())?;
            self.phase("previewingRewards");
            let folder = tempfile::tempdir().map_err(|_| "预览目录不可用")?;
            let journal =
                crate::receipts::Journal::new(&folder.path().join("never-written.sqlite3"));
            let identity = crate::spending::identity(
                &context.account,
                context.channel.id(),
                role.rid,
                &role.server_id,
            )
            .map_err(|e| e.to_string())?;
            let engine =
                crate::free_rewards::Engine::new(session, &journal, &identity, &operation.cancel)?;
            let results = vec![
                engine.sign(true, role).await,
                engine.mail(true, role).await,
                engine.daily_gift(true, role).await,
                engine.online(true, role).await,
                engine.point_gold(true, true, role).await,
                engine.login_rewards(true, role).await,
                engine.month_cards(true, role).await,
                engine.task_rewards(true, 0, false, role).await,
                engine.task_rewards(true, 0, true, role).await,
                engine.chests(true, 100, role).await,
            ];
            self.active(&operation)?;
            if folder.path().join("never-written.sqlite3").exists() {
                return Err("只读预览产生了非预期凭据".into());
            }
            Ok(results)
        }
        .await;
        self.finish(&operation);
        result
    }

    pub async fn clock_control_for_probe(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
        mode: crate::transport::ClockControlMode,
    ) -> Result<crate::transport::ClockControlReport, String> {
        let operation = self.begin()?;
        let result = async {
            crate::login::legacy_process::ensure_absent()?;
            let context = self.context.lock().await;
            let context = context
                .as_ref()
                .filter(|context| context.generation == generation)
                .ok_or("时钟对照连接已变化")?;
            let role = context
                .selected
                .as_ref()
                .filter(|role| role.rid == rid && role.server_id == server_id)
                .ok_or("时钟对照角色身份不符")?;
            if context.role_lease.is_none() {
                return Err("时钟对照未持有原角色会话".into());
            }
            let session = context
                .session
                .as_ref()
                .filter(|session| session.is_connected())
                .ok_or("时钟对照连接不可用")?;
            self.check_policy(&operation).await?;
            self.license
                .lock()
                .await
                .check(&context.account, role, chrono::Utc::now().timestamp())
                .map_err(|cause| cause.to_string())?;
            self.active(&operation)?;
            self.phase("clockControl");
            session
                .clock_control_for_probe(mode, &operation.cancel)
                .await
                .map_err(|cause| cause.to_string())
        }
        .await;
        self.finish(&operation);
        result
    }

    pub async fn transport_observer_for_probe(&self) -> Option<crate::transport::Observer> {
        self.context
            .lock()
            .await
            .as_ref()?
            .session
            .as_ref()
            .map(Session::observer)
    }

    pub async fn observe_idle_for_probe(&self, seconds: u64) -> Result<Value, String> {
        if !(1..=130).contains(&seconds) {
            return Err("空闲验收时长无效".into());
        }
        let operation = self.begin()?;
        let result=async {
            let context=self.context.lock().await;
            let session=context.as_ref().and_then(|c|c.session.as_ref()).filter(|s|s.is_connected()).ok_or("没有可观察的连接")?;
            let before=session.cached().await;
            let sequence=before.last().map_or(0,|p|p.sequence);
            self.phase("observingIdle");
            tokio::select! {
                _=operation.cancel.cancelled()=>return Err("空闲验收已取消".into()),
                _=tokio::time::sleep(std::time::Duration::from_secs(seconds))=>{},
            }
            self.active(&operation)?;
            let packets=session.cached().await.into_iter().filter(|p|p.sequence>sequence).collect::<Vec<_>>();
            let heartbeats=packets.iter().filter(|p|p.command==1199 && p.data.as_ref().and_then(|v|v["time"].as_u64()).is_some_and(|n|n>0)).count();
            Ok(serde_json::json!({"passed":session.is_connected() && !packets.is_empty(),"seconds":seconds,
                "confirmedHeartbeatReplies":heartbeats,"newReceivedPackets":packets.len(),"connectedAtEnd":session.is_connected(),"gameplayWrites":0}))
        }.await;
        self.finish(&operation);
        result
    }

    pub async fn close_transport_for_probe(&self) -> Result<(), String> {
        if self
            .operation
            .lock()
            .map_err(|_| "登录状态不可用")?
            .is_some()
        {
            return Err("登录操作未结束".into());
        }
        let context = self.context.lock().await;
        let session = context
            .as_ref()
            .and_then(|c| c.session.as_ref())
            .ok_or("没有已连接角色")?;
        session.close().await;
        Ok(())
    }
}
