//! One closed guild-war-box consumer; no public mixed task enablement.
use super::{Engine, Kind, ResultSummary};
use crate::{economic_callers::guildwar_box::GuildBoxAdmission, transport::guildwar_box::Answer};
use serde_json::json;

pub(crate) mod native;

impl Engine<'_> {
    pub(crate) async fn guildwar_box(&self, admission: GuildBoxAdmission) -> ResultSummary {
        let mut result = ResultSummary::new("guildwar");
        let work = async {
            if self.identity != admission.identity() {
                return Err("Guild claim identity is not the original engine".into());
            }
            admission.recheck()?;
            self.journal.check_guildwar_box_journal(&admission)?;
            if !admission.enabled() {
                result.kind = Kind::Skipped;
                result.detail = "Guild-war box disabled in original settings".into();
                return Ok::<(), String>(());
            }
            self.check()?;
            if !admission.dry() {
                self.journal.guildwar_box_clear(self.identity)?;
            }
            let original = self
                .session
                .read_guildwar_box(admission.clone(), None, self.cancel)
                .await?;
            result.evidence.push(original.evidence());
            if admission.dry() {
                result.kind = Kind::Queried;
                result.remaining_rewards = usize::from(original.target().is_some());
                result.detail = "Guild-war box inspected without a claim".into();
                return Ok(());
            }
            let Some(target) = original.target() else {
                result.kind = Kind::Ready;
                result.detail =
                    "No unclaimed eligible guild-war box in the current native window".into();
                return Ok(());
            };
            // Keep this original target across BOTH independent SQLite boundaries.
            let mut permit = self
                .journal
                .reserve_guildwar_box(target.clone(), original.now())?;
            let preflight = async {
                let fresh = self
                    .session
                    .read_guildwar_box(admission.clone(), Some(target.clone()), self.cancel)
                    .await?;
                admission.recheck()?;
                permit.prepare(fresh.now())?;
                let fresh = self
                    .session
                    .read_guildwar_box(admission.clone(), Some(target.clone()), self.cancel)
                    .await?;
                admission.recheck()?;
                self.check()?;
                Ok::<_, String>(fresh)
            }
            .await;
            if let Err(cause) = preflight {
                return Err(match permit.unsent() {
                    Ok(()) => cause,
                    Err(save) => format!("{cause}; same-live not-sent receipt failed: {save}"),
                });
            }
            let answer = self
                .session
                .claim_guildwar_box(admission.clone(), permit, self.cancel)
                .await
                .map_err(|error| error.to_string())?;
            let Answer::Claim {
                mut permit,
                result: claim,
            } = answer
            else {
                return Err("Wrong guild-war claim result".into());
            };
            let claim = *claim?;
            let settled = target.settle(claim.after, &claim.ack)?;
            // Native action settlement is retained even if persistence/publication fails.
            result.done = 1;
            result.evidence.push(settled.evidence().clone());
            permit.settle(&settled)?;
            admission.recheck()?;
            let final_read = self
                .session
                .read_guildwar_box(admission.clone(), None, self.cancel)
                .await?;
            target.settle(final_read, &claim.ack)?;
            self.check()?;
            result.kind = Kind::Completed;
            result.detail =
                "One guild-war box claim independently settled; income not inferred".into();
            result.evidence.push(
                json!({"receiptReopened":true,"claimSettled":true,"actualIncomeProven":false}),
            );
            Ok(())
        }
        .await;
        match work {
            Ok(()) => result,
            Err(cause) => result.failed(cause),
        }
    }
}

#[cfg(test)]
#[path = "guildwar_box_tests.rs"]
mod tests;
