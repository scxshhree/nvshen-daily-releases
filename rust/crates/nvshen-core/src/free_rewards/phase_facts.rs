//! Native execution facts, separate from display summaries and never send authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PhaseOutcome {
    Complete,
    Deferred,
    FailedWithoutNewWrite,
    Unresolved,
    StoppedAfterConfirmation,
}

pub(crate) struct PhaseFacts {
    unresolved: bool,
    confirmed: usize,
    settled: bool,
    deferred: bool,
    succeeded: bool,
    terminal:Option<PhaseTerminal>,
    observation:Option<PhaseObservation>,
}
impl PhaseFacts {
    pub(super) fn new() -> Self {
        Self {
            unresolved: false,
            confirmed: 0,
            settled: false,
            deferred: false,
            succeeded: false,
            terminal:None,
            observation:None,
        }
    }
    pub(super) fn reserved(&mut self) {
        self.unresolved = true;
    }
    pub(super) fn unsent_saved(&mut self) {
        self.unresolved = false;
    }
    pub(super) fn confirmed(&mut self, count: usize) {
        self.confirmed = count;
        self.settled = true;
        self.unresolved = false;
    }
    pub(super) fn deferred(&mut self) {
        self.deferred = true;
    }
    pub(super) fn succeeded(&mut self) {
        self.succeeded = true;
    }
    pub(crate) fn confirmed_count(&self) -> usize {
        self.confirmed
    }
    pub(crate) fn outcome(&self) -> PhaseOutcome {
        if self.unresolved {
            PhaseOutcome::Unresolved
        } else if !self.succeeded && self.settled {
            PhaseOutcome::StoppedAfterConfirmation
        } else if !self.succeeded {
            PhaseOutcome::FailedWithoutNewWrite
        } else if self.deferred {
            PhaseOutcome::Deferred
        } else {
            PhaseOutcome::Complete
        }
    }
    pub(crate) fn can_continue(&self) -> bool {
        matches!(
            self.outcome(),
            PhaseOutcome::Complete | PhaseOutcome::Deferred
        )
    }
}

enum PhaseObservation{
    Claim(crate::economic_callers::dispatch_claim::DispatchAdmission,super::dispatch_claim_native::Quote),
    Idle{pool:crate::legacy_idle::Pool,identity:String,nonce:crate::assets::SessionNonce},
    ClaimDisabled(crate::economic_callers::dispatch_claim::DispatchAdmission),
}
enum PhaseTerminal{
    Claim(std::sync::Arc<crate::receipts::dispatch_claim::ConfirmedClaimTerminal>),
    Idle(std::sync::Arc<crate::receipts::ConfirmedIdleTerminal>),
}
impl PhaseFacts{
    pub(super) fn observed_claim(&mut self,caller:crate::economic_callers::dispatch_claim::DispatchAdmission,quote:super::dispatch_claim_native::Quote){self.observation=Some(PhaseObservation::Claim(caller,quote));}
    pub(super) fn observed_claim_disabled(&mut self,caller:crate::economic_callers::dispatch_claim::DispatchAdmission){self.observation=Some(PhaseObservation::ClaimDisabled(caller));}
    pub(super) fn observed_idle(&mut self,pool:crate::legacy_idle::Pool,identity:&str,nonce:crate::assets::SessionNonce){self.observation=Some(PhaseObservation::Idle{pool,identity:identity.into(),nonce});}
    fn require_observation(&self,command:u16,identity:&str,nonce:crate::assets::SessionNonce)->Result<(),String>{match &self.observation{
        Some(PhaseObservation::Claim(caller,quote))if command==23806=>{caller.row().check_result_custody()?;
            if caller.identity()!=identity||caller.nonce()!=nonce||quote.nonce()!=nonce{return Err("Foreign original claim read observation".into());}
            let canonical=super::dispatch_claim_native::State::parse(serde_json::to_value(quote.state()).map_err(|error|error.to_string())?)?;
            if canonical!=*quote.state(){return Err("Original dispatch quote changed".into());}Ok(())},
        Some(PhaseObservation::Idle{pool,identity:held,nonce:original})if command==13018=>{if held!=identity||*original!=nonce{return Err("Foreign original idle read observation".into());}pool.rewards()?;Ok(())},
        Some(PhaseObservation::ClaimDisabled(caller))if command==23806=>{caller.row().check_result_custody()?;if caller.identity()!=identity||caller.nonce()!=nonce||caller.row().options().enabled{return Err("Foreign disabled claim observation".into());}Ok(())},
        _=>Err("Original successful phase has no actual typed read observation".into()),
    }}
    pub(super) fn retain_claim(&mut self,terminal:std::sync::Arc<crate::receipts::dispatch_claim::ConfirmedClaimTerminal>)->Result<(),String>{
        if self.terminal.is_some()||terminal.count()!=self.confirmed{return Err("Dispatch phase terminal count/owner changed".into());}terminal.require_original()?;self.terminal=Some(PhaseTerminal::Claim(terminal));Ok(())
    }
    pub(super) fn retain_idle(&mut self,terminal:std::sync::Arc<crate::receipts::ConfirmedIdleTerminal>)->Result<(),String>{
        if self.terminal.is_some()||self.confirmed!=1{return Err("Idle phase terminal count/owner changed".into());}terminal.require_original()?;self.terminal=Some(PhaseTerminal::Idle(terminal));Ok(())
    }
    pub(crate) fn require_original_terminal(&self,command:u16,identity:&str,nonce:crate::assets::SessionNonce)->Result<(),String>{
        match &self.terminal{
            Some(PhaseTerminal::Claim(fact)) if command==23806=>{if fact.identity()!=identity||fact.nonce()!=nonce{return Err("Foreign original dispatch claim terminal".into());}fact.require_original()},
            Some(PhaseTerminal::Idle(fact)) if command==13018=>{if fact.identity()!=identity||fact.nonce()!=nonce{return Err("Foreign original idle terminal".into());}fact.require_original()},
            None if self.confirmed==0&&!self.unresolved=>{if self.succeeded||self.deferred{self.require_observation(command,identity,nonce)}else{Ok(())}},_=>Err("Original native phase confirmed count has no retained terminal".into()),
        }
    }
}
