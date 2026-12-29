//! Private reward producer facts. The returned summary is display-only.
use super::*;
use crate::daily_complete::{DailyStep,StepDisposition};
use crate::receipts::daily_complete::{DailyReceiptFacts,DailyTrack};
use std::sync::Arc;
pub(crate) struct DailyFreeFacts{step:Arc<DailyStep>,terminal:DailyReceiptFacts}
impl DailyFreeFacts{
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{if !self.step.same(step){return Err("Foreign direct DAILY reward producer".into());}self.terminal.require_step(step)}
    pub(crate) fn recorded_at(&self)->i64{self.terminal.recorded_at()}
    pub(crate) fn disposition(&self)->StepDisposition{self.terminal.disposition()}
    pub(crate) fn remaining(&self)->u32{self.terminal.remaining()}
    pub(crate) fn tail_may_continue(&self)->bool{!matches!(self.disposition(),StepDisposition::ReadFailed|StepDisposition::ExplicitRejection)||!self.terminal.had_wire_attempt()}
}
pub(crate) struct DailyFreeRun{pub(crate) summary:ResultSummary,pub(crate) native:Result<DailyFreeFacts,String>}

fn point_gold_enabled(options: &Value) -> Result<bool, String> {
    let boolean = |key: &str, default| {
        options.get(key).map_or(Ok(default), |value| {
            value.as_bool().ok_or("原日常点金开关必须为布尔值".to_owned())
        })
    };
    // The original daily task validates the paid switch but never spends on it.
    boolean("do_adv", false)?;
    boolean("do_base", true)
}

impl Engine<'_>{
    pub(crate) fn close_joint_idle_native(&self,step:Arc<DailyStep>,phase:&super::phase_facts::PhaseFacts,dry:bool)->Result<DailyReceiptFacts,String>{
        let track=self.daily.as_ref().ok_or("Original independent hangji receipt track missing")?;
        if !track.step().same(&step)||step.key()!="hangji"{return Err("Foreign independent hangji producer".into());}
        let outcome=phase.outcome();let success=matches!(outcome,super::phase_facts::PhaseOutcome::Complete|super::phase_facts::PhaseOutcome::Deferred);
        // Use the original track's actually observed last native time, exactly
        // as the ordinary registered hangji producer. The joint's initial start
        // does not timestamp a later independent terminal.
        self.daily_end("hangji",success);
        self.daily_remaining("hangji",usize::from(!success||outcome==super::phase_facts::PhaseOutcome::Deferred))?;
        track.close("hangji",dry,false)
    }
    pub(crate) fn receipt_journal(&self)->&Journal{self.composite_journal.as_ref().or(self.daily_journal.as_ref()).unwrap_or(self.journal)}
    pub(super) fn daily_end(&self,key:&str,ok:bool){if let Some(track)=&self.daily{track.end_control(key,ok);}if let Some(track)=&self.composite{track.end_control(key,ok);}}
    pub(super) fn daily_remaining(&self,key:&str,count:usize)->Result<(),String>{if let Some(track)=&self.daily{track.set_remaining(key,count)?;}if let Some(track)=&self.composite{track.set_remaining(key,count)?;}Ok(())}
    pub(super) fn with_daily(mut self,step:Arc<DailyStep>)->Result<Self,String>{
        if self.daily.is_some()||self.composite.is_some(){return Err("Duplicate DAILY reward binding".into());}step.read_current(self.session.scope_nonce())?;
        let track=DailyTrack::capture(step,&self.journal.path_for_daily())?;self.daily_journal=Some(self.journal.with_daily(track.clone())?);self.daily=Some(track);Ok(self)
    }
    pub(crate) fn with_daily_original_custody(mut self,step:Arc<DailyStep>,custody:Arc<crate::settings::daily_complete::FreeJournalCustody>)->Result<Self,String>{
        if self.daily.is_some()||self.composite.is_some()||self.dispatch_guard.is_some(){return Err("Independent hangji cannot reuse maintenance phase owners".into());}
        let track=DailyTrack::capture_with_original_custody(step,&self.journal.path_for_daily(),custody.clone())?;
        self.daily_journal=Some(self.journal.with_daily(track.clone())?);self.daily=Some(track);self.dispatch_receipts=Some(custody);Ok(self)
    }
    pub(crate) async fn run_daily_free(&self,step:Arc<DailyStep>,role:&Role)->DailyFreeRun{
        let key=step.key().to_owned();let task=match key.as_str(){"hangji"=>"hangji","goldtouch"=>"goldtouch",_=>"actchain"};let make=||Engine::new(self.session,self.journal,self.identity,self.cancel)?.with_daily(step.clone());
        let mut engine=match make(){Ok(engine)=>engine,Err(reason)=>return DailyFreeRun{summary:ResultSummary::failure(task,reason.clone()),native:Err(reason)}};
        let options=match step.parameters(){Ok(value)=>value.clone(),Err(reason)=>return DailyFreeRun{summary:ResultSummary::failure(task,reason.clone()),native:Err(reason)}};
        let flag=|name:&str,default:bool|options.get(name).map_or(Ok(default),|v|v.as_bool().ok_or("Original DAILY reward boolean changed".to_owned()));
        let parsed=async{
            let dry=flag("dry_run",false)?;let mut configured=false;
            if key=="hangji"&&!dry{engine.bind_daily_idle_lock(step.standalone_idle_lock_v8(engine.journal)?,role)?;}
            let summary=match key.as_str(){
                "hangji"=>{let headroom=options.get("idle_headroom").map_or(Ok(2000),|value|value.as_u64().and_then(|value|u32::try_from(value).ok()).filter(|value|*value<=100000).ok_or("Original hangji headroom changed".to_owned()))?;
                    let(summary,phase)=engine.idle_observed(dry,true,headroom,role).await;engine.daily_end("hangji",phase.can_continue());engine.daily_remaining("hangji",usize::from(phase.outcome()==super::phase_facts::PhaseOutcome::Deferred||!phase.can_continue()))?;summary},
                "sign"=>engine.sign(dry,role).await,"dailygift"=>engine.daily_gift(dry,role).await,"7day"=>engine.login_rewards(dry,role).await,
                "yueka"=>engine.month_cards(dry,role).await,"online"=>engine.online(dry,role).await,"mail"=>engine.mail(dry,role).await,
                "goldtouch"=>{let enabled=point_gold_enabled(&options)?;configured=!enabled;engine.point_gold(dry&&enabled,enabled,role).await},
                "friendenergy"=>{let opts=friends::Options{dry,onekey:flag("onekey",true)?,agree:flag("agree",true)?};configured=!opts.enabled();engine.friends(opts,role).await},
                "feat"=>{let max=options.get("max_claim").map_or(Ok(5),|v|v.as_u64().filter(|n|*n<=50).ok_or("Original DAILY achievement cap changed".to_owned()))?;configured=max==0;engine.task_rewards(dry,max as u8,true,role).await},
                "orderact"=>{let known=serde_json::json!({"claim":options["claim"],"submit_tasks":options["submit_tasks"],"max_claim":options["max_claim"],"dry_run":options["dry_run"]});
                    let opts=new_order::Options::from_saved(&known)?;configured=!opts.enabled();engine.new_order(opts,role).await},
                "festival"=>{let known=serde_json::json!({"max_claim":options["max_claim"],"dry_run":options["dry_run"]});
                    let opts=festival::Options::from_saved(&known)?;configured=!opts.enabled();engine.festival_complete_v8(opts,&step,role).await?},
                _=>return Err("Not a closed direct free DAILY producer".to_owned()),
            };
            let preview=dry&&!(key=="goldtouch"&&configured);
            let native=engine.daily.as_ref().ok_or("Original DAILY reward track missing".to_owned()).and_then(|track|track.close(&key,preview,configured)).map(|terminal|DailyFreeFacts{step:step.clone(),terminal});
            Ok::<_,String>((summary,native))
        }.await;
        match parsed{Ok((mut summary,native))=>{if let Err(reason)=&native{summary.kind=Kind::Pending;summary.detail.push_str(&format!("；原DAILY事实未结清：{reason}"));summary.remaining_rewards=summary.remaining_rewards.max(1);}DailyFreeRun{summary,native}},Err(reason)=>{
            // This arm is reached only before a selected producer returned a
            // terminal. A reservation/attempted/historical row still makes
            // close fail; a pure option/read failure can be reported and retried.
            engine.daily_end(&key,false);
            let native=engine.daily.as_ref().ok_or("Original DAILY reward track missing".to_owned()).and_then(|track|{if key=="hangji"{track.set_remaining(&key,1)?;}track.close(&key,false,false)}).map(|terminal|DailyFreeFacts{step,terminal});
            let mut summary=ResultSummary::failure(task,reason);if key=="hangji"{summary.remaining_rewards=1;}DailyFreeRun{summary,native}
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_gold_daily_keeps_free_defaults_and_never_enables_from_paid_setting() {
        assert!(point_gold_enabled(&json!({})).unwrap());
        assert!(point_gold_enabled(&json!({"do_base": true, "do_adv": true})).unwrap());
        assert!(!point_gold_enabled(&json!({"do_base": false, "do_adv": true})).unwrap());
        assert!(point_gold_enabled(&json!({"do_base": 0})).is_err());
        assert!(point_gold_enabled(&json!({"do_base": false, "do_adv": "false"})).is_err());
    }
}

impl Engine<'_>{
    pub(crate) fn with_composite(mut self,scope:crate::login::service::festivalclaim_scope::StageScope,clock:&NativeTime)->Result<Self,String>{
        if self.daily.is_some()||self.composite.is_some()||self.dispatch_guard.is_some()||self.dispatch_receipts.is_some()||self.joint_idle_lock.is_some(){return Err("重复复合奖励绑定".into());}
        scope.current(self.session)?;let at=clock.server_time_for(self.session,NativeClockUse::MutationPreparation).map_err(|error|error.to_string())?;
        let track=crate::receipts::festivalclaim::CompositeTrack::capture(scope,&self.journal.path_for_daily(),self.session,at)?;
        self.composite_journal=Some(self.journal.with_composite(track.clone())?);self.composite=Some(track);Ok(self)
    }
}
