//! Reuse an already bound TCP fixture; task execution is the actual NativeDriver.
use super::*;
impl Controller {
    pub(crate) fn connected_recruit180_fixture(service:LoginService)->Self {
        struct Connected(Arc<NativeDriver>);
        impl Driver for Connected {
            fn run_daily_complete_v8(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
                owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,key:String,cancel:CancellationToken)
                ->Operation<crate::login::service::CompleteDailyStepRun> {
                self.0.clone().run_daily_complete_v8(state,admission,owner,key,cancel)
            }
            fn run_daily_arena315(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
                owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,cancel:CancellationToken)
                ->Operation<crate::login::service::ArenaNativeFacts315> {
                self.0.clone().run_daily_arena315(state,admission,owner,cancel)
            }
            fn run_daily190(self:Arc<Self>,state:LoginSnapshot,admission:ExecutionAdmission,
                owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,cancel:CancellationToken)
                ->Operation<crate::login::service::RecruitNativeFacts180> {
                self.0.clone().run_daily190(state,admission,owner,cancel)
            }
            fn connect(self:Arc<Self>,_account:LoginAccount,_cancel:CancellationToken)->Operation<LoginSnapshot> {
                Box::pin(async {Err("Configured batch fixture requires SelectedLogin custody".into())})
            }
            fn connect_selected(self:Arc<Self>,selected:SelectedLogin,cancel:CancellationToken)->Operation<LoginSnapshot> {
                Box::pin(async move {
                    if cancel.is_cancelled() {return Err("Fixture cancelled before connection".into());}
                    self.0.0.recruit180_connected_selected_fixture(selected).await
                })
            }
            fn run(self:Arc<Self>,state:LoginSnapshot,keys:Vec<String>,admission:ExecutionAdmission,
                cancel:CancellationToken)->Operation<Batch> {self.0.clone().run(state,keys,admission,cancel)}
            fn disconnect(self:Arc<Self>)->Operation<()> {self.0.clone().disconnect()}
            fn snapshot(self:Arc<Self>)->Operation<LoginSnapshot> {self.0.clone().snapshot()}
            fn cancel(&self) {self.0.cancel();}
        }
        let driver=Mutex::new(Some(Arc::new(Connected(Arc::new(NativeDriver(service)))) as Arc<dyn Driver>));
        Self::with_factory(Arc::new(move ||driver.lock().map_err(|_|"Fixture factory unavailable")?
            .take().ok_or_else(||"Fixture driver already selected".to_owned())))
    }
}
