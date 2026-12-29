use super::{model,store::{Finish,Reservation},Edit,Profile,ProfileSnapshot,Store,Target};
use crate::{accounts::{Snapshot as AccountsSnapshot,Store as Accounts},batch::{Controller as Batch,Mode,Request,Status},settings::Store as Settings,tasks::ExecutionAdmission};
use crate::login::service::{LoginService, Snapshot as LoginSnapshot};
use serde::Serialize;
use std::{collections::{BTreeSet,HashMap},path::PathBuf,sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}}};
#[derive(Clone)]pub struct Controller{inner:Arc<Inner>}
struct Inner{paths:Mutex<Option<(PathBuf,PathBuf)>>,current:Mutex<Vec<String>>,foreground:Mutex<Option<Arc<LoginService>>>,runs:Mutex<HashMap<String,Run>>,paused:AtomicBool,closing:AtomicBool,started:AtomicBool,turn:tokio::sync::Mutex<()>,error:Mutex<Option<String>>,admission:Mutex<Option<Arc<dyn Fn()->Result<(),String>+Send+Sync>>>,#[cfg(all(test,windows))]test_batch:Mutex<Option<Batch>>}
#[derive(Clone)]struct Run{batch:Batch,id:String,reservation:Arc<Reservation>,store:Store}
#[derive(Serialize)]#[serde(rename_all="camelCase")]
pub struct Snapshot{pub profiles:ProfileSnapshot,pub active:bool,pub paused:bool,pub current_account_ids:Vec<String>,pub manual_targets:HashMap<String,Vec<Target>>,pub runs:Vec<RunView>,pub error:Option<String>}
#[derive(Serialize)]#[serde(rename_all="camelCase")]
pub struct RunView{pub schedule_id:String,pub batch:crate::batch::Snapshot}
impl Default for Controller{fn default()->Self{Self{inner:Arc::new(Inner{paths:Mutex::new(None),current:Mutex::new(vec![]),foreground:Mutex::new(None),runs:Mutex::new(HashMap::new()),paused:AtomicBool::new(false),closing:AtomicBool::new(false),started:AtomicBool::new(false),turn:tokio::sync::Mutex::new(()),error:Mutex::new(None),admission:Mutex::new(None),#[cfg(all(test,windows))]test_batch:Mutex::new(None)})}}}
fn now()->i64{chrono::Utc::now().timestamp()}
impl Controller{
    pub fn initialize(&self,root:PathBuf,leases:PathBuf)->Result<(),String>{
        crate::accounts::no_redirect(&root).map_err(|_|"定时数据目录不可用")?;
        let mut paths=self.inner.paths.lock().map_err(|_|"定时状态不可用")?;
        if paths.as_ref().is_some_and(|old|old!=&(root.clone(),leases.clone())){return Err("定时拥有者已绑定另一数据目录".into());}*paths=Some((root,leases));Ok(())
    }
    pub fn bind_foreground_service(&self, service: Arc<LoginService>) -> Result<(), String> {
        let mut bound = self.inner.foreground.lock().map_err(|_| "定时前台连接不可用")?;
        if bound.as_ref().is_some_and(|old| !Arc::ptr_eq(old, &service)) {
            return Err("定时计划已绑定另一前台连接拥有者".into());
        }
        *bound = Some(service);
        Ok(())
    }
    fn foreground(&self) -> Result<Option<Arc<LoginService>>, String> {
        Ok(self.inner.foreground.lock().map_err(|_| "定时前台连接不可用")?.clone())
    }
    fn paths(&self)->Result<(PathBuf,PathBuf),String>{self.inner.paths.lock().map_err(|_|"定时状态不可用")?.clone().ok_or("定时拥有者尚未初始化".into())}
    fn data(&self)->Result<PathBuf,String>{let(root,_)=self.paths()?;crate::migration::generation::folder(&root)}
    fn store(&self)->Result<Store,String>{Ok(Store::new(self.data()?.join("scheduler-v1.json")))}
    pub fn set_host_admission(&self,check:Arc<dyn Fn()->Result<(),String>+Send+Sync>)->Result<(),String>{*self.inner.admission.lock().map_err(|_|"定时准入不可用")?=Some(check);Ok(())}
    fn current(&self)->Result<(),String>{
        let check=self.inner.admission.lock().map_err(|_|"定时准入不可用")?.clone();if let Some(check)=check{check()?;}
        if self.inner.closing.load(Ordering::SeqCst)||self.inner.paused.load(Ordering::SeqCst){return Err("定时任务已暂停或正在收尾".into());}let(root,_)=self.paths()?;if crate::migration::generation::source_hold(&root)?{return Err("原设备仍处于迁移暂停，未派发定时任务".into());}crate::login::legacy_process::ensure_absent()}
    pub fn report_error(&self,error:String){if let Ok(mut value)=self.inner.error.lock(){*value=Some(error);}}
    pub fn start_timer(&self){
        if self.inner.started.swap(true,Ordering::SeqCst){return;}
        let this=self.clone();tokio::spawn(async move{
            loop{if this.inner.closing.load(Ordering::SeqCst){break;}
                if !this.inner.paused.load(Ordering::SeqCst){if let Err(error)=this.dispatch_at(now(),None,None,None).await{if let Ok(mut value)=this.inner.error.lock(){*value=Some(error);}}}
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            }
        });
    }
    pub fn save(&self,revision:Option<&str>,edit:Edit)->Result<ProfileSnapshot,String>{self.current()?;self.store()?.save(revision,edit,now())}
    pub fn save_following_current(&self,revision:Option<&str>,edit:Edit)->Result<ProfileSnapshot,String>{self.current()?;self.store()?.save_selection(revision,edit,now(),true)}
    pub async fn remove(&self, revision: Option<&str>, id: &str) -> Result<ProfileSnapshot, String> {
        let _turn = self.inner.turn.lock().await;
        self.current()?;
        if self.inner.runs.lock().map_err(|_|"定时状态不可用")?.contains_key(id) {
            return Err("此定时计划仍在运行或收尾，未移除".into());
        }
        self.store()?.remove(revision,id,now())
    }
    pub fn set_enabled(&self,revision:Option<&str>,id:&str,enabled:bool)->Result<ProfileSnapshot,String>{if enabled{self.current()?;}self.store()?.set_enabled(revision,id,enabled,now())}
    pub fn import_legacy(&self,revision:Option<&str>)->Result<ProfileSnapshot,String>{
        self.current()?;
        let data = self.data()?;
        let settings = Settings::new(data.join("settings-v1.protected"));
        let (saved, source) = settings.task_admission(settings.snapshot()?.revision.as_deref())?;
        let source = source.ok_or("请先导入原设置以定位原定时文件")?;
        let account_store = Accounts::new(data.join("accounts-v1.json"));
        let accounts = account_store.snapshot().map_err(|error|error.to_string())?;
        if accounts.accounts.is_empty() {
            return Err("请先导入原账号，再导入定时计划；原计划未修改".into());
        }
        Store::new(data.join("scheduler-v1.json")).import_legacy_checked(
            revision, &source.join("schedule.json"), now(), chrono::Local::now().offset().local_minus_utc(),
            |profile| {
                if profile.legacy_accounts.is_empty() { return Ok(vec![]); }
                resolve(profile, &accounts, &[], false).and_then(|ids| targets(&ids, &accounts))
                    .map_err(|_| "原定时派发待核实，但尚未找到全部原角色绑定；请先导入原账号".into())
            },
            || {
                self.current()?;
                if self.data()? != data
                    || settings.task_admission(saved.revision.as_deref())?.1.as_deref() != Some(source.as_path())
                    || account_store.snapshot().map_err(|error|error.to_string())?.revision != accounts.revision
                {
                    return Err("原账号或设置已变化，定时计划未导入".into());
                }
                Ok(())
            },
        )
    }
    pub fn import_if_present(&self)->Result<(),String>{
        self.current()?;if self.store()?.snapshot(now())?.revision.is_some(){return Ok(());}
        if let Some(source)=Settings::new(self.data()?.join("settings-v1.protected")).legacy_source()?{if source.join("schedule.json").try_exists().map_err(|_|"原定时文件状态不可用")?{self.import_legacy(None)?;}}Ok(())
    }
    pub fn bind_current(&self,ids:Vec<String>)->Result<(),String>{
        self.current()?;let snapshot=Accounts::new(self.data()?.join("accounts-v1.json")).snapshot().map_err(|error|error.to_string())?;
        if ids.len()>1000||ids.iter().collect::<BTreeSet<_>>().len()!=ids.len()||ids.iter().any(|id|!snapshot.accounts.iter().any(|row|&row.id==id&&row.enabled&&row.has_password&&row.primary_role.is_some())){return Err("当前定时账号选择不属于原保存且已绑定的账号".into());}
        *self.inner.current.lock().map_err(|_|"定时选择不可用")?=ids;Ok(())
    }
    /// Observe ownership without settling any runs or updating scheduler/history files.
    pub async fn has_live_runs(&self)->Result<bool,String>{
        let _turn=self.inner.turn.lock().await;
        Ok(!self.inner.runs.lock().map_err(|_|"定时状态不可用")?.is_empty())
    }
    pub async fn snapshot(&self)->Result<Snapshot,String>{
        let _turn=self.inner.turn.lock().await;self.settle(now()).await?;
        let data=self.data()?;
        let profiles=Store::new(data.join("scheduler-v1.json")).snapshot(now())?;let runs=self.inner.runs.lock().map_err(|_|"定时状态不可用")?.iter().map(|(key,run)|(key.clone(),run.clone())).collect::<Vec<_>>();
        let mut views=Vec::new();for(key,run)in runs{views.push(RunView{schedule_id:key,batch:run.batch.snapshot().await});}
        let current_account_ids=self.inner.current.lock().map_err(|_|"定时选择不可用")?.clone();
        let mut manual_targets=HashMap::new();
        if !profiles.rows.is_empty(){
            // An unreadable account library must not hide earlier scheduler receipts.
            let accounts_store=Accounts::new(data.join("accounts-v1.json"));
            if let Ok(accounts)=accounts_store.snapshot(){
                let service=if profiles.rows.iter().any(|p|p.follows_foreground){self.foreground()?}else{None};
                let foreground=if let Some(service)=&service{
                    let state=service.snapshot().await;
                    resolve_foreground_account(&accounts,&state).ok()
                        .filter(|id|foreground_ready(service,&accounts_store,&accounts,id)).zip(state.account)
                }else{None};
                for p in &profiles.rows{
                    let ids=if p.follows_foreground{
                        foreground.as_ref().filter(|(_,name)|legacy_name_matches(p,name)).map(|(id,_)|vec![id.clone()])
                    }else{resolve(p,&accounts,&current_account_ids,true).ok()};
                    if let Some(rows)=ids.and_then(|ids|targets(&ids,&accounts).ok()){
                        if rows.iter().map(|r|(r.rid,&r.server_id)).collect::<BTreeSet<_>>().len()==rows.len(){manual_targets.insert(p.id.clone(),rows);}
                    }
                }
            }
        }
        self.require_data(&data)?;
        Ok(Snapshot{profiles,active:!views.is_empty(),paused:self.inner.paused.load(Ordering::SeqCst),current_account_ids,manual_targets,runs:views,error:self.inner.error.lock().map_err(|_|"定时状态不可用")?.clone()})
    }
    fn require_data(&self,expected:&std::path::Path)->Result<(),String>{
        if self.data()?.as_path()!=expected{return Err("定时数据目录已变化，请重新读取计划".into());}
        Ok(())
    }
    pub async fn run_once(&self,id:&str,revision:&str,expected_targets:&[Target])->Result<(),String>{self.dispatch_at(now(),Some(id),Some(revision),Some(expected_targets)).await}
    #[cfg(test)]
    pub(crate) async fn tick_at(&self,at:i64,only:Option<&str>,manual:bool)->Result<(),String>{
        if manual!=only.is_some(){return Err("无效的定时运行请求".into());}
        if let Some(id)=only{
            let view=self.snapshot().await?;
            self.dispatch_at(at,Some(id),view.profiles.revision.as_deref(),view.manual_targets.get(id).map(Vec::as_slice)).await
        }else{self.dispatch_at(at,None,None,None).await}
    }
    async fn dispatch_at(&self,at:i64,only:Option<&str>,expected:Option<&str>,expected_targets:Option<&[Target]>)->Result<(),String>{
        let _turn=self.inner.turn.lock().await;self.settle(at).await?;self.current()?;
        let manual=only.is_some();
        if !manual{self.import_if_present()?;}let data=self.data()?;let store=Store::new(data.join("scheduler-v1.json"));let profiles=store.snapshot(at)?;
        if manual&&(expected.is_none()||profiles.revision.as_deref()!=expected){return Err("定时计划已变化，请重新读取后再运行".into());}
        let selected=profiles.rows.iter().filter(|profile|only.map_or(model::due(profile,at),|id|id==profile.id)).cloned().collect::<Vec<_>>();
        if manual&&selected.is_empty(){return Err("定时计划不存在".into());}
        let service=if profiles.rows.iter().any(|p|p.follows_foreground){self.foreground()?}else{None};
        let foreground=if let Some(service)=&service { Some(service.snapshot().await) } else { None };
        let mut failed=false;
        for profile in selected{
            self.current()?;let label=profile.name.clone();
            let result=(||->Result<(),String>{
            if self.inner.runs.lock().map_err(|_|"定时状态不可用")?.contains_key(&profile.id){if manual{return Err("此计划仍在运行或收尾".into());}return Ok(());}
            // Use one revision for both the execution selection and reservation.
            // A concurrent edit must not authorize an older task/account snapshot.
            let fresh=store.snapshot(at)?;
            if manual&&fresh.revision.as_deref()!=expected{return Err("定时计划已变化，请重新读取后再运行".into());}
            let profile=fresh.rows.iter().find(|row|row.id==profile.id).cloned().ok_or("定时计划已变化，请重新读取")?;
            if let Some(error)=&profile.error{return Err(error.clone());}
            let accounts_store=Accounts::new(data.join("accounts-v1.json"));let accounts=accounts_store.snapshot().map_err(|error|error.to_string())?;
            let ids=if profile.follows_foreground{
                let state=foreground.as_ref().ok_or("原定时计划需要已登录的前台保存角色")?;
                let id=resolve_foreground_account(&accounts,state)?;
                if !state.account.as_deref().is_some_and(|name|legacy_name_matches(&profile,name)){
                    return Err("原定时指定账号不是当前前台连接，本次未切换账号".into());
                }
                vec![id]
            }else{
                let current=self.inner.current.lock().map_err(|_|"定时选择不可用")?.clone();
                resolve(&profile,&accounts,&current,true)?
            };
            let selected_targets=targets(&ids,&accounts)?;
            if manual&&expected_targets!=Some(selected_targets.as_slice()){return Err("定时账号、角色或区服已变化，请重新核对运行目标".into());}
            if selected_targets.iter().map(|target|(target.rid,&target.server_id)).collect::<BTreeSet<_>>().len()!=selected_targets.len(){return Err("所选定时账号绑定同一角色，未重复排队".into());}
            let(_,lease_root)=self.paths()?;
            let ready=if profile.follows_foreground{vec![]}else{lease_preflight(&ids,&accounts,&lease_root)?};
            for pending in fresh.rows.iter().filter(|row|row.holds_role()){
                let held=if !pending.targets.is_empty(){pending.targets.clone()}else{
                    return Err("原定时派发没有可验证的持久角色绑定，未改绑到当前账号或新别名".into());
                };
                if held.iter().any(|old|selected_targets.iter().any(|target|old.rid==target.rid&&old.server_id==target.server_id)){return Err("同一角色有旧定时启动待核实，未使用别名或新日期重发".into());}
            }
            let settings_store=Settings::new(data.join("settings-v1.protected"));let settings=settings_store.snapshot()?;
            let keys=crate::cycle_groups::canonical_keys(if profile.tasks.is_empty(){settings.selected.clone()}else{profile.tasks.clone()});automatic(&keys,&settings.params,settings.workspace.full_approval)?;
            let selection=accounts_store.select_batch(accounts.revision.as_deref(),&ids).map_err(|error|error.to_string())?;
            let admission=ExecutionAdmission::load(&settings_store,settings.revision.as_deref(),&data.join("free-rewards-v1.sqlite3"))?;
            if !admission.full_approval() && !admission.manual_spending(&keys)?.is_empty() {
                return Err("此定时计划包含需要单次手动确认的消费，请调整原保存参数".into());
            }
            self.current()?;self.require_data(&data)?;
            let borrowed=if profile.follows_foreground{
                let service=service.clone().ok_or("原定时计划需要已登录的前台保存角色")?;
                Some(Batch::with_scheduler_foreground(service,&selection)?)
            }else{None};
            let reservation={
                let current=if profile.follows_foreground{None}else{Some(self.inner.current.lock().map_err(|_|"定时选择不可用")?)};
                let guard=selection.guard_for(&ids[0]).map_err(|e|e.to_string())?.ok_or("定时账号来源未绑定")?;
                // This shared account-document lock protects all selected rows through the reservation.
                let _account_lock=guard.send_permit().map_err(|e|e.to_string())?;
                if let Some(current)=current.as_deref(){
                    if resolve(&profile,&accounts,current,true)?!=ids{return Err("定时当前账号选择已变化，请重新核对".into());}
                }
                Arc::new(store.reserve(if manual{expected}else{fresh.revision.as_deref()},&profile.id,selected_targets,at,manual)?)
            };
            if let Err(error)=self.current().and_then(|_|self.require_data(&data)){store.finish(&reservation,Finish::NotStarted,at)?;return Err(error);}
            let(_,leases)=self.paths()?;
            #[cfg(all(test,windows))]let batch=if let Some(batch)=borrowed{batch}else{self.inner.test_batch.lock().map_err(|_|"定时测试批次不可用")?.take().unwrap_or_else(||Batch::with_lease_root(leases))};
            #[cfg(not(all(test,windows)))]let batch=borrowed.unwrap_or_else(||Batch::with_lease_root(leases));
            let mut runs=self.inner.runs.lock().map_err(|_|"定时状态不可用")?;
            if let Err(error)=self.current().and_then(|_|self.require_data(&data)){store.finish(&reservation,Finish::NotStarted,at)?;return Err(error);}
            drop(ready);let started=batch.start(Request{accounts:selection,mode:Mode::Tasks,concurrency:12,keys,admission:admission.for_scheduler(&reservation)});
            match started{
                Ok(id)=>{
                    if self.inner.paused.load(Ordering::SeqCst)||self.inner.closing.load(Ordering::SeqCst){batch.begin_power_pause();}
                    let accepted=store.accepted(&reservation,&id,at);
                    if accepted.is_err(){batch.begin_power_pause();}
                    let run=Run{batch,id,reservation,store:store.clone()};runs.insert(profile.id,run);
                    accepted?;
                }
                Err(error)=>{store.finish(&reservation,Finish::NotStarted,at)?;return Err(error);}
            }Ok(())})();
            if let Err(error)=result{failed=true;if let Ok(mut current)=self.inner.error.lock(){*current=Some(format!("{label}：{error}"));}if manual{return Err(error);}}
        }if !failed{if let Ok(mut error)=self.inner.error.lock(){*error=None;}}Ok(())
    }
    async fn settle(&self,at:i64)->Result<(),String>{
        let runs=self.inner.runs.lock().map_err(|_|"定时状态不可用")?.iter().map(|(key,run)|(key.clone(),run.clone())).collect::<Vec<_>>();
        for(key,run)in runs{let state=run.batch.snapshot().await;if state.active{continue;}
            let (result,detail)=Self::settled_result(&state);
            let profile=run.store.snapshot(at)?.rows.into_iter().find(|row|row.id==run.reservation.id).ok_or("原定时计划缺失")?;
            // Original uncertainty survives a failed disconnect and a process restart.
            if result=="pending"&&profile.dispatch_state=="started"&&profile.last_result=="running"{
                run.store.record_batch(&run.reservation,&run.id,result,detail,&state,at)?;
            }
            if state.holds_sessions{run.batch.disconnect_all(&run.id).await?;}
            if result!="pending"&&profile.dispatch_state=="started"&&profile.last_result=="running"{
                run.store.record_batch(&run.reservation,&run.id,result,detail,&state,at)?;
            }
            // A failed acceptance commit remains reserved, never automatically
            // promoted or reset from the later worker outcome.

            self.inner.runs.lock().map_err(|_|"定时状态不可用")?.remove(&key);
        }Ok(())
    }
    pub(super) fn settled_result(state:&crate::batch::Snapshot)->(&'static str,&str){
        use crate::free_rewards::Kind;
        for row in &state.rows{
            if let Some(task)=row.results.iter().find(|task|task.kind==Kind::Pending){return ("pending",&task.detail);}
        }
        if let Some(row)=state.rows.iter().find(|row|row.status==Status::Pending){return ("pending",&row.detail);}
        let detail=state.cleanup_error.as_deref().or_else(||state.rows.first().map(|row|row.detail.as_str())).unwrap_or("原账号批次已结束");
        if let Some(row)=state.rows.iter().find(|row|row.status==Status::Cancelled){return ("cancelled",state.cleanup_error.as_deref().unwrap_or(&row.detail));}
        if state.cleanup_error.is_some()||state.rows.is_empty()||state.rows.iter().any(|row|
            !matches!(row.status,Status::Completed|Status::Incomplete)||row.history_error.is_some()
            ||row.results.iter().any(|task|task.kind==Kind::Failed)){return ("failed",detail);}
        if let Some(row)=state.rows.iter().find(|row|row.status==Status::Incomplete||!row.remaining.is_empty()
            ||row.results.iter().any(|task|matches!(task.kind,Kind::Skipped|Kind::Deferred))){
            return ("incomplete",&row.detail);
        }
        ("completed",detail)
    }
    #[cfg(all(test,windows))]
    pub(crate) fn test_batch(&self,batch:Batch){*self.inner.test_batch.lock().unwrap()=Some(batch);}
    pub fn stop(&self,id:&str,run_id:&str)->Result<(),String>{
        let run=self.inner.runs.lock().map_err(|_|"定时状态不可用")?.get(id).cloned().ok_or("此计划没有活动批次")?;
        if run_id!=run.id{return Err("此定时批次已变化，未停止当前批次".into());}
        run.batch.stop(run_id)
    }
    pub fn begin_power_pause(&self){self.inner.paused.store(true,Ordering::SeqCst);if let Ok(runs)=self.inner.runs.lock(){for run in runs.values(){run.batch.begin_power_pause();}}}
    pub async fn drain_power_pause(&self)->Result<(),String>{
        self.begin_power_pause();let _turn=self.inner.turn.lock().await;
        let runs=self.inner.runs.lock().map_err(|_|"定时状态不可用")?.values().cloned().collect::<Vec<_>>();
        for run in runs{run.batch.begin_power_pause();run.batch.drain_power_pause().await?;}self.settle(now()).await
    }
    pub fn resume_power(&self)->Result<(),String>{if self.inner.closing.load(Ordering::SeqCst){return Err("定时拥有者正在退出".into());}self.inner.paused.store(false,Ordering::SeqCst);Ok(())}
    pub fn begin_shutdown(&self){self.inner.closing.store(true,Ordering::SeqCst);self.begin_power_pause();if let Ok(runs)=self.inner.runs.lock(){for run in runs.values(){run.batch.begin_shutdown();}}}
    pub async fn shutdown(&self)->Result<(),String>{self.begin_shutdown();let _turn=self.inner.turn.lock().await;
        let runs=self.inner.runs.lock().map_err(|_|"定时状态不可用")?.values().cloned().collect::<Vec<_>>();for run in runs{run.batch.shutdown().await?;}self.settle(now()).await}
}
fn legacy_name_matches(profile:&Profile,account:&str)->bool{
    profile.legacy_accounts.is_empty()||profile.legacy_accounts.as_slice()==[account]
}
fn resolve_foreground_account(accounts:&AccountsSnapshot,state:&LoginSnapshot)->Result<String,String>{
    let (account,channel,role)=match (state.connected,state.account.as_deref(),state.channel,state.selected.as_ref()){
        (true,Some(account),Some(channel),Some(role))=>(account,channel,role),
        _=>return Err("原定时计划需先登录当前保存角色，本次未另开连接".into()),
    };
    let mut rows=accounts.accounts.iter().filter(|row|row.account==account&&row.channel==channel);
    let row=rows.next().filter(|row|row.enabled&&row.has_password&&row.primary_role.as_ref()
        .is_some_and(|binding|binding.rid==role.rid&&binding.server_id==role.server_id&&binding.name==role.name))
        .ok_or("当前前台角色不是已启用的保存主角色，原定时未运行")?;
    if rows.next().is_some(){return Err("当前前台账号保存记录不唯一，原定时未运行".into());}
    Ok(row.id.clone())
}
fn foreground_ready(service:&LoginService,store:&Accounts,accounts:&AccountsSnapshot,id:&str)->bool{
    let Some(row)=accounts.accounts.iter().find(|row|row.id==id)else{return false;};
    let Some(binding)=row.primary_role.as_ref()else{return false;};
    let Ok(selection)=store.select_batch(accounts.revision.as_deref(),&[id.to_owned()])else{return false;};
    let Ok(Some(guard))=selection.guard_for(id)else{return false;};
    service.inspect_saved_foreground(&guard,&row.account,row.channel,binding).is_ok_and(|state|state.is_some())
}
fn resolve(profile:&Profile,accounts:&AccountsSnapshot,current:&[String],enabled:bool)->Result<Vec<String>,String>{
    let ids=if !profile.account_ids.is_empty(){profile.account_ids.clone()}else if !profile.legacy_accounts.is_empty(){
        profile.legacy_accounts.iter().map(|name|{let rows=accounts.accounts.iter().filter(|row|&row.account==name).collect::<Vec<_>>();if rows.len()!=1{return Err("原定时账号名称在渠道中不唯一或已缺失，未改绑".to_owned());}Ok(rows[0].id.clone())}).collect::<Result<Vec<_>,String>>()?
    }else{current.to_vec()};
    if ids.is_empty()||ids.iter().collect::<BTreeSet<_>>().len()!=ids.len()||ids.iter().any(|id|!accounts.accounts.iter().any(|row|&row.id==id&&(!enabled||row.enabled)&&row.has_password&&row.primary_role.is_some())){return Err("定时需要当前已选择且绑定的保存账号，原账号未自动替换".into());}Ok(ids)
}
fn targets(ids:&[String],accounts:&AccountsSnapshot)->Result<Vec<Target>,String>{ids.iter().map(|id|{let row=accounts.accounts.iter().find(|row|&row.id==id).ok_or("原定时账号缺失")?;let role=row.primary_role.as_ref().ok_or("原定时角色未绑定")?;Ok(Target{account_id:id.clone(),rid:role.rid,server_id:role.server_id.clone()})}).collect()}
fn automatic(keys:&[String],params:&std::collections::BTreeMap<String,serde_json::Value>,full_approval:bool)->Result<(),String>{
    if keys.is_empty()||keys.len()>1000||keys.iter().collect::<BTreeSet<_>>().len()!=keys.len()||keys.iter().any(|key|key=="guildrace"){return Err("定时任务为空、重复或含仅手动公会副本".into());}
    let plan=crate::plan(keys)?;if !plan.runnable{return Err(plan.reason.into());}
    for key in keys{let row=params.get(key).ok_or("定时原保存参数缺失")?;if row["dry_run"]==true{continue;}
        if !full_approval && (["recruit","lucky"].contains(&key.as_str())&&row.get("free_only").is_some_and(|value|value!=&serde_json::Value::Bool(true))||key=="helper"&&(row["dj_2"]==true||row["dj_3"]==true)){return Err("此定时计划包含原版要求手动确认的消费，请调整原保存参数".into());}
    }Ok(())
}

fn lease_preflight(ids:&[String],accounts:&AccountsSnapshot,root:&std::path::Path)->Result<Vec<crate::login::lease::Lease>,String>{
    let mut held=Vec::new();let mut roles=BTreeSet::new();
    for id in ids{let row=accounts.accounts.iter().find(|row|&row.id==id).ok_or("原定时账号缺失")?;
        held.push(crate::login::lease::Lease::account(root,&row.account,row.channel)?);
        let role=row.primary_role.as_ref().ok_or("原定时角色未绑定")?;roles.insert((role.rid,role.server_id.clone()));}
    for(rid,server)in roles{held.push(crate::login::lease::Lease::role(root,rid,&server)?);}Ok(held)
}
