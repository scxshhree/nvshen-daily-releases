//! Only the native DAILY execution can construct these scheduling conclusions.
use super::*;
use crate::care::runtime_store::daily190::DailyResult190;
impl Completion {
    pub(in crate::care) fn from_native_daily190(plan:&Plan,reports:&[DailyResult190])->Result<Self> {
        if plan.native_complete_v8()?{return Self::from_complete_daily_v8(plan,reports);}
        let expected=plan.daily_identities190()?.into_iter().collect::<BTreeSet<_>>();
        let mut roles=BTreeMap::new();let mut at=plan.captured_at();
        for report in reports {
            plan.daily_time190(report.at)?;
            if report.keys!=plan.daily_keys190(&report.identity)? {return Err(invalid());}
            at=at.max(report.at);
            let result=if report.not_started {
                if report.recruit_complete.is_some()||report.arena_complete315.is_some()||report.guildboss_complete.is_some() {return Err(invalid());}
                ResultKind::NotStarted
            } else {
                let mut native=BTreeMap::new();
                if let Some(complete)=report.recruit_complete {native.insert("recruit",complete);}
                if let Some(complete)=report.arena_complete315 {
                    if !plan.native_arena315()? {return Err(invalid());}
                    native.insert("arena",complete);
                }
                if let Some(complete)=report.guildboss_complete {
                    if !plan.native_guildboss()? {return Err(invalid());}
                    native.insert("guildboss",complete);
                }
                if native.is_empty()||native.keys().any(|key|!report.keys.iter().any(|original|original.as_str()==*key)) {return Err(invalid());}
                let steps=report.keys.iter().map(|key| {
                    let completed=native.get(key.as_str()).copied();
                    Step {key:Some(key.clone()),ok:Some(completed==Some(true)),retryable:completed.is_none(),
                        deferred:completed.is_none(),finalization:false,
                        detail:Some(match (key.as_str(),completed) {
                            ("recruit",Some(true))=>"Native90003 completion confirmed",
                            ("recruit",Some(false))=>"Native90003 completion not reached; no automatic replay",
                            ("arena",Some(true))=>"Native90005 completion confirmed",
                            ("arena",Some(false))=>"Native90005 completion not reached; no automatic replay",
                            ("guildboss",Some(true))=>"Native90013 completion confirmed",
                            ("guildboss",Some(false))=>"Native90013 completion not reached; no automatic replay",
                            _=>"Not started by this native step; original retry preserved",
                        }.into())}
                }).collect::<Vec<_>>();
                ResultKind::Daily(Daily {steps,control_retryable:false,errors:false,
                    complete:report.keys.iter().all(|key|native.get(key.as_str())==Some(&true))})
            };
            if roles.insert(report.identity.clone(),RoleReport {reason:"Original native DAILY recruit result".into(),result}).is_some() {
                return Err(invalid());
            }
        }
        if roles.keys().cloned().collect::<BTreeSet<_>>()!=expected {return Err(invalid());}
        Ok(Self {binding:binding(plan)?,at,roles})
    }
}
