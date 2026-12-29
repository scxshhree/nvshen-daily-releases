//! Retained native attempt identities for read-only failure reconciliation only.
use super::*;
use crate::economic::{recruit::attempt193::AttemptObservation193,Journal};

pub(crate) enum NativeOwner193 {
    Draw(action::ActionOwner),
    Cleanup(cleanup::CleanupOwner),
}

pub(crate) struct Attempt193 {
    retained_at:std::time::Instant,
    owner:NativeOwner193,
    journal:Journal,
}

impl Attempt193 {
    pub(super) fn draw(owner:action::ActionOwner,journal:Journal)->Self {
        Self {retained_at:std::time::Instant::now(),owner:NativeOwner193::Draw(owner),journal}
    }
    pub(super) fn cleanup(owner:cleanup::CleanupOwner,journal:Journal)->Self {
        Self {retained_at:std::time::Instant::now(),owner:NativeOwner193::Cleanup(owner),journal}
    }
    pub(crate) fn native(&self)->&NativeOwner193 {&self.owner}
    pub(crate) fn original(&self)->Result<(),String> {
        match &self.owner {
            NativeOwner193::Draw(owner)=>owner.check_original(),
            NativeOwner193::Cleanup(owner)=>owner.original(),
        }
    }
    pub(crate) fn journal_current(&self)->Result<(),String> {
        match &self.owner {
            NativeOwner193::Draw(owner)=>owner.journal_current193(),
            NativeOwner193::Cleanup(owner)=>owner.journal_current193(),
        }
    }
    pub(crate) fn wire_possible(&self)->bool {
        match &self.owner {
            NativeOwner193::Draw(owner)=>owner.wire_possible193(),
            NativeOwner193::Cleanup(owner)=>owner.wire_possible193(),
        }
    }
    pub(super) fn require_invocation(&self,admission:&ReadAdmission,run:uuid::Uuid)->Result<(),String> {
        match &self.owner {
            NativeOwner193::Draw(owner)=>owner.require_invocation193(admission,run),
            NativeOwner193::Cleanup(owner)=>owner.require_invocation193(admission,run),
        }
    }
    pub(super) fn reconcile(&self)->Result<AttemptObservation193,String> {
        self.journal.observe_native_attempt193(self).map_err(|error|error.to_string())
    }
    pub(super) fn evidence(&self,observed:Result<&AttemptObservation193,&str>)->Value {
        let (family,run,attempt)=match &self.owner {
            NativeOwner193::Draw(owner)=>("draw",owner.run_id(),owner.attempt_id()),
            NativeOwner193::Cleanup(owner)=>("cleanup",owner.run_id(),owner.attempt_id()),
        };
        match observed {
            Ok(observed)=>json!({"family":family,"run":run.simple().to_string(),
                "attempt":attempt.simple().to_string(),"state":observed.phase(),"elapsedSecs":self.retained_at.elapsed().as_secs(),
                "pending":observed.pending(),"wireMayHaveEntered":observed.wire_possible(),
                "observationUncertain":false,"grantsReplay":false}),
            Err(error)=>json!({"family":family,"run":run.simple().to_string(),
                "attempt":attempt.simple().to_string(),"state":"observation_unavailable",
                "pending":true,"wireMayHaveEntered":self.wire_possible(),
                "observationUncertain":true,"detail":error,"grantsReplay":false}),
        }
    }
}

impl CallLife {
    pub(super) fn retain_attempt193(&self,attempt:Attempt193)->Result<(),Cause> {
        self.check()?;
        if let Some(sink)=&self.attempts193 {
            let mut rows=sink.lock().map_err(|_|Cause::ScopeChanged)?;
            if rows.len()>=60 {return Err(Cause::ScopeChanged);}
            rows.push(attempt);
        }
        #[cfg(all(test,windows))]
        action::configured180::test_after_attempt_retained230(self);
        Ok(())
    }
}
