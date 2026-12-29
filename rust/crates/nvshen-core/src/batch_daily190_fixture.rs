//! Connected TCP contexts for the actual timer coordinator, never fake results.
use super::*;
impl Controller {
    pub(crate) fn daily190_connected_timer_fixture(services:Vec<LoginService>)->Self {
        Self::daily190_connected_timer_observed_fixture(services,Vec::new())
    }
    pub(crate) fn daily190_connected_timer_observed_fixture(services:Vec<LoginService>,
        selected:Vec<Option<Arc<tokio::sync::Notify>>>)->Self {
        Self::daily190_timer_options315(services,selected,false)
    }
    pub(crate) fn daily190_connected_timer_shared_clock315(services:Vec<LoginService>,
        selected:Vec<Option<Arc<tokio::sync::Notify>>>)->Self {
        Self::daily190_timer_options315(services,selected,true)
    }
    fn daily190_timer_options315(services:Vec<LoginService>,selected:Vec<Option<Arc<tokio::sync::Notify>>>,
        actual_clock:bool)->Self {
        struct Connected(Arc<NativeDriver>,Option<Arc<tokio::sync::Notify>>,bool);
        impl Driver for Connected {
            fn run_manual_daily(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
                refresh:bool,cancel:CancellationToken)->Operation<Batch> {
                self.0.clone().run_manual_daily(state,admission,refresh,cancel)
            }
            fn run_daily_complete_v8(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
                owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,key:String,cancel:CancellationToken)
                ->Operation<crate::login::service::CompleteDailyStepRun> {
                self.0.clone().run_daily_complete_v8(state,admission,owner,key,cancel)
            }
            fn run_daily_guildboss(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
                owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,cancel:CancellationToken)
                ->Operation<crate::login::service::GuildbossNativeFacts> {
                self.0.clone().run_daily_guildboss(state,admission,owner,cancel)
            }
            fn run_daily_arena315(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
                owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,cancel:CancellationToken)
                ->Operation<crate::login::service::ArenaNativeFacts315> {
                self.0.clone().run_daily_arena315(state,admission,owner,cancel)
            }
            fn run_maintenance(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
                prepared:crate::economic_callers::dispatch_plan::read_admission::PreparedRead,cancel:CancellationToken)
                ->Operation<crate::login::service::DispatchRun> {
                self.0.clone().run_maintenance(state,admission,prepared,cancel)
            }
            fn connect(self:Arc<Self>,_account:LoginAccount,_cancel:CancellationToken)->Operation<LoginSnapshot> {
                Box::pin(async {Err("Native DAILY timer fixture requires original selected account".into())})
            }
            fn connect_selected(self:Arc<Self>,selected:SelectedLogin,cancel:CancellationToken)->Operation<LoginSnapshot> {
                Box::pin(async move {
                    if cancel.is_cancelled() {return Err("Native DAILY timer fixture stopped before connect".into());}
                    let snapshot=self.0.0.recruit180_connected_selected_fixture(selected).await?;
                    if let Some(ready)=&self.1 {ready.notify_one();}
                    if self.2 {self.0.0.recruit_timer_native_clock315(&cancel).await?;}
                    Ok(snapshot)
                })
            }
            fn scheduler_time(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
                prepared:crate::economic_callers::dispatch_plan::read_admission::PreparedRead,cancel:CancellationToken)
                ->Operation<crate::login::service::SchedulerTime> {
                self.0.clone().scheduler_time(state,admission,prepared,cancel)
            }
            fn run_daily190(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
                owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,cancel:CancellationToken)
                ->Operation<crate::login::service::RecruitNativeFacts180> {
                self.0.clone().run_daily190(state,admission,owner,cancel)
            }
            fn run(self:Arc<Self>,state:LoginSnapshot,keys:Vec<String>,admission:ExecutionAdmission,
                cancel:CancellationToken)->Operation<Batch> {self.0.clone().run(state,keys,admission,cancel)}
            fn disconnect(self:Arc<Self>)->Operation<()> {self.0.clone().disconnect()}
            fn snapshot(self:Arc<Self>)->Operation<LoginSnapshot> {self.0.clone().snapshot()}
            fn cancel(&self) {self.0.cancel();}
        }
        let drivers=Mutex::new(services.into_iter().enumerate().map(|(index,service)|Arc::new(Connected(Arc::new(NativeDriver(service)),selected.get(index).cloned().flatten(),actual_clock))
            as Arc<dyn Driver>).collect::<VecDeque<_>>());
        Self::with_factory(Arc::new(move ||drivers.lock().map_err(|_|"DAILY fixture pool unavailable")?
            .pop_front().ok_or_else(||"DAILY fixture pool exhausted".to_owned())))
    }
}
