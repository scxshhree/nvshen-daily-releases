//! Pure DAILY maintenance recipe. These values mint no reservation, Step or sender.
use super::*;
use crate::daily_complete::profile::Profile;

impl Plan {
    pub(crate) fn capture_complete_daily_v8(
        original_row:Option<&Value>,protected_row:Option<&Value>,care_document:&Value,
        provenance:Provenance,profile:&Profile,edited:bool,
    )->Result<Self>{
        #[cfg(all(test,windows))]
        let _dispatch_recipe_build=crate::transport::arena235::cost235_test("dispatch.complete-daily.recipe-build");
        profile.require_complete_replay_v8()?;
        bounded(original_row.unwrap_or(&Value::Null),128_000)?;
        bounded(protected_row.unwrap_or(&Value::Null),128_000)?;
        if !profile.keys().iter().any(|key|key=="dispatch")
            ||profile.original().get("dispatch")!=protected_row
            ||(!edited&&original_row.is_some()&&original_row!=protected_row)
            ||original_row.is_some_and(|row|!row.is_object())
            ||crate::care::for_identity(care_document,provenance.role.identity())?!=*profile.effective_care_v8()
        {return Err("Complete DAILY dispatch recipe differs from its saved task/role profile".into());}
        let invocation=profile.step_parameters("dispatch")?;
        let row=object(invocation,"Invalid complete DAILY maintenance invocation")?;
        if row.get("maintenance")!=Some(&json!(true))
            ||row.get("unlimited")!=Some(&json!(true))
            ||row.get("auto_speedup")!=Some(&json!(false))
        {return Err("Complete DAILY dispatch invocation is not its original maintenance branch".into());}
        let care=care_options(row.get("options").ok_or("Missing complete DAILY maintenance options")?)?;
        // The registered Python maintenance branch ignores the ordinary task's
        // hidden normal-mode fields. Parse the canonical empty ordinary row to
        // retain those old typed defaults and the original spending profile;
        // no Maintenance Plan or permission is constructed as an intermediate.
        let mut plan=Self::capture(Some(&json!({})),care_document,provenance,Entry::Manual,None)?;
        let saved_gold=optional_number(row,"gold_budget",0,100_000)?;
        let diamond=row.get("diamond_refresh").and_then(Value::as_bool)
            .ok_or("Missing complete DAILY diamond refresh choice")?;
        let assignments=if care.enabled{care.maximum}else{0};
        let refreshes=if care.enabled{care.refresh_maximum}else{0};
        let mut gold=if row.contains_key("gold_budget"){saved_gold}else{Some(120)};
        if !care.unlimited{gold=Some(gold.unwrap_or(u32::MAX).min(care.cycle_gold).min(care.day_gold));}
        let phases=Phases{prepare_idle:false,claim:assignments>0,assign:assignments>0,
            refresh:assignments>0&&refreshes>0,maintenance_idle:care.idle_enabled};
        let binding=digest(&serde_json::to_vec(&json!({
            "kind":"complete-daily-dispatch-plan-v8","revision":plan.provenance.revision,
            "archive":plan.provenance.archive,"sources":plan.provenance.sources,
            "identity":plan.provenance.role.identity,"originalRow":original_row,
            "protectedRow":protected_row,"edited":edited,"care":care_document,
            "completeDailyProfile":profile,"invocation":invocation,
        })).map_err(|_|"Complete DAILY dispatch plan binding cannot be encoded")?);
        plan.entry=Entry::CompleteDailyV8;plan.mode=Mode::Maintenance;
        plan.original_row=original_row.cloned();plan.care=care;
        plan.remaining=Remaining{binding,assignments,refreshes,gold};plan.phases=phases;
        plan.paid_refresh_allowed=diamond&&plan.care.diamond_refresh;
        plan.complete_daily_v8=Some(profile.clone());
        Ok(plan)
    }
    pub(crate) fn complete_daily_profile_v8(&self)->Option<&Profile>{self.complete_daily_v8.as_ref()}
}

#[cfg(test)]
#[path="dispatch_daily_v8_plan_tests.rs"]
mod tests;
