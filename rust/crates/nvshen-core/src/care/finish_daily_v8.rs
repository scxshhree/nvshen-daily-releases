//! Only direct private producer reports can settle the new complete DAILY reservation.
use super::*;
use crate::daily_complete::StepDisposition;
impl Completion{
    pub(in crate::care) fn from_complete_daily_v8(plan:&Plan,reports:&[crate::care::runtime_store::daily190::DailyResult190])->Result<Self>{
        if !plan.native_complete_v8()?{return Err(invalid());}let expected=plan.daily_identities190()?.into_iter().collect::<BTreeSet<_>>();let mut roles=BTreeMap::new();let mut at=plan.captured_at();
        for report in reports{
            if report.keys!=plan.daily_keys190(&report.identity)?{return Err(invalid());}
            let profile=plan.complete_profile_v8(&report.identity)?;let order=profile.keys().iter().cloned().chain(["$finalizer".to_owned()]).chain(profile.tail().iter().cloned()).collect::<Vec<_>>();
            let native=report.complete_steps.as_ref().ok_or_else(invalid)?;if native.iter().map(|r|r.key.clone()).collect::<Vec<_>>()!=order{return Err(invalid());}
            if native.iter().any(|fact|fact.initial_read_failed){
                let failures=native.iter().filter(|fact|fact.initial_read_failed).collect::<Vec<_>>();
                if failures.len()!=1||failures[0].disposition!=StepDisposition::ReadFailed||native.iter().any(|fact|!fact.initial_read_failed&&fact.disposition!=StepDisposition::NotStarted){return Err(invalid());}
                let fact=failures[0];plan.daily_time190(fact.at)?;at=at.max(fact.at);
                if roles.insert(report.identity.clone(),RoleReport{reason:"Original initial DAILY read failed before gameplay or finalization".into(),result:ResultKind::Daily(Daily{steps:vec![],control_retryable:true,errors:false,complete:false})}).is_some(){return Err(invalid());}continue;
            }
            if report.recruit_complete.is_some()||report.arena_complete315.is_some()||report.guildboss_complete.is_some(){return Err(invalid());}
            let mut steps=Vec::new();let mut complete=true;let mut finalizer_seen=false;
            for fact in native{
                plan.daily_time190(fact.at)?;at=at.max(fact.at);let finalizer=fact.key=="$finalizer";
                let(ok,retryable,deferred)=match fact.disposition{
                    StepDisposition::Confirmed|StepDisposition::AlreadySatisfied|StepDisposition::ConfiguredNoAction=>(true,false,fact.remaining>0),
                    StepDisposition::Preview=>(true,false,true),
                    StepDisposition::Deferred=>(true,false,true),
                    StepDisposition::ReadFailed=>(false,true,false),
                    StepDisposition::NotStarted=>(false,true,true),
                    StepDisposition::ExplicitRejection|StepDisposition::HistoricalFence=>(false,false,false),
                };
                if finalizer{finalizer_seen=true;if profile.finalization_blocked(){if fact.disposition!=StepDisposition::NotStarted{return Err(invalid());}complete=false;}}
                complete&=ok&&!deferred&&fact.remaining==0;
                steps.push(Step{key:if finalizer{None}else{Some(fact.key.clone())},ok:Some(ok),retryable,deferred,finalization:finalizer,
                    detail:Some(format!("Original native DAILY {:?}; remaining={}",fact.disposition,fact.remaining))});
            }
            if !finalizer_seen{return Err(invalid());}
            // Historical exclusions come from the SAME before-ledger witness.
            // They are not native completion facts and cannot disappear merely
            // because the remaining selected steps completed this round.
            for key in profile.exclusions(){
                let reason=profile.historical_exclusions().get(key).cloned().unwrap_or_else(||"该项目保留待核实记录，本轮只执行其他独立项目".into());
                complete=false;steps.push(Step{key:Some(key.clone()),ok:Some(false),retryable:false,deferred:false,finalization:false,detail:Some(reason)});
            }
            let result=ResultKind::Daily(Daily{steps,control_retryable:false,errors:false,complete});
            if roles.insert(report.identity.clone(),RoleReport{reason:"Original complete DAILY direct producer chain".into(),result}).is_some(){return Err(invalid());}
        }
        if roles.keys().cloned().collect::<BTreeSet<_>>()!=expected{return Err(invalid());}Ok(Self{binding:binding(plan)?,at,roles})
    }
}
