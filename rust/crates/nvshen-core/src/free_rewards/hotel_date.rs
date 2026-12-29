use super::{Engine, Kind, ResultSummary};
use crate::economic_callers::hotel_date::DateAdmission;
use serde_json::json;
pub(crate) mod native;
pub(crate) mod rules;

impl Engine<'_> {
    pub(crate) async fn hotel_date(&self, admission: DateAdmission) -> ResultSummary {
        self.hotel_date_answer(admission).await.0
    }
    pub(crate) async fn hotel_date_answer(&self,admission:DateAdmission)->(ResultSummary,Result<Option<DailyDateFacts>,String>){
        let mut native_end=crate::daily_complete::StepDisposition::ReadFailed;let mut terminals=Vec::new();let mut had_wire=false;
        let mut result = ResultSummary::new("date");
        let work = async {
            admission.recheck()?;
            if self.identity != admission.identity() {
                return Err("Hotel date identity differs from original engine".into());
            }
            self.journal.hotel_date_path(&admission)?;
            if admission.plan().tiers.is_empty() {
                result.kind = Kind::Skipped;
                native_end=crate::daily_complete::StepDisposition::ConfiguredNoAction;
                result.detail = "No original hotel-date tier selected".into();
                return Ok::<(), String>(());
            }
            self.check()?;
            if !admission.plan().dry {
                self.journal.hotel_date_can_observe(&admission)?;
            }
            let Some(mut current) = self
                .session
                .observe_hotel_date(admission.clone(), None, self.cancel)
                .await?
            else {
                native_end=crate::daily_complete::StepDisposition::Deferred;
                result.kind = Kind::Queried;
                result.detail =
                    "No eligible BID positively observed; roster completeness/absence not inferred"
                        .into();
                result.evidence.push(
                    json!({"positiveEligibleOwnershipObserved":false,"completeRosterProven":false}),
                );
                return Ok(());
            };
            result.evidence.push(current.evidence());
            if admission.plan().dry {
                native_end=crate::daily_complete::StepDisposition::Preview;
                result.kind = Kind::Queried;
                result.remaining_rewards = usize::from(current.quota());
                result.detail = "Hotel date original tiers and native quota inspected".into();
                return Ok(());
            }
            let selected = current.partner();
            let mut resume = if admission.daily_step().is_some() {
                self.journal.resume_unsent_date(&current,&admission)?
            } else { None };
            for (tier_index, tier) in admission.plan().tiers.iter().enumerate() {
                for repeat in 0..tier.times {
                    if resume.as_ref().is_some_and(|p| p.target().position() != (tier_index, repeat)) {
                        continue;
                    }
                    if resume.is_none() && current.quota() == 0 {
                        native_end=crate::daily_complete::StepDisposition::Confirmed;
                        result.kind = if result.done > 0 {
                            Kind::Completed
                        } else {
                            Kind::Ready
                        };
                        result.detail = format!("酒店約會已确认 {} 次，今日剩余 0 次",result.done);
                        return Ok(());
                    }
                    if result.done > 0 {
                        let fresh = self
                            .session
                            .observe_hotel_date(admission.clone(), Some(selected), self.cancel)
                            .await?
                            .ok_or("Hotel-date selected BID has no positive observation")?;
                        if fresh.quota() != current.quota() {
                            return Err("Hotel-date quota changed before original target".into());
                        }
                        current = fresh;
                    }
                    let permit = if let Some(permit) = resume.take() {
                        result.evidence.push(json!({"resumedAfterConfirmedSteps":permit.prefix().len()}));
                        permit
                    } else {
                        let target = current.target(tier_index, repeat)?;
                        self.journal.reserve_hotel_date(target).map_err(|failure| {
                            result.evidence.extend(failure.wait_evidence);
                            failure.reason
                        })?
                    };
                    result.evidence.push(permit.receipt_waits());
                    had_wire=true;
                    let mut report = self
                        .session
                        .run_hotel_date(admission.clone(), permit, self.cancel)
                        .await?;
                    if admission.daily_step().is_some()&&report.done&&report.failure.is_none(){terminals.push(report.daily_terminal.take().ok_or("Original date DAILY terminal missing")?);}
                    result.done += usize::from(report.done);
                    result.evidence.extend(report.evidence.iter().cloned());
                    result.evidence.push(
                        json!({"knownNodeActions":report.nodes.len(),"actualIncomeProven":false}),
                    );
                    if let Some(error) = &report.failure {
                        return Err(error.clone());
                    }
                    current = report
                        .after
                        .clone()
                        .ok_or("Hotel date settled without final quota publication")?;
                    self.check()?;
                    admission.recheck()?;
                }
            }
            native_end=crate::daily_complete::StepDisposition::Confirmed;
            result.kind = Kind::Completed;
            result.detail = format!(
                "酒店約會已确认 {} 次，今日剩余 {} 次",
                result.done, current.quota()
            );
            Ok(())
        }
        .await;
        let at=if admission.daily_step().is_some(){self.clock().await.unwrap_or(0)}else{0};
        let native=DailyDateFacts::capture(&admission,terminals,native_end,work.is_err(),at,had_wire,self.journal);
        let result=match work{Ok(())=>result,Err(cause)=>result.failed(cause)};(result,native)
    }
}
#[cfg(test)]
#[path = "hotel_date_tests.rs"]
mod tests;
#[path="hotel_date_daily.rs"]pub(crate) mod daily;
pub(crate) use daily::DailyDateFacts;
