//! Same selection, clock bounds and deadline as the owning original action.
use super::*;
use crate::login::service::stonedun_read_admission::ReadAdmission;

impl Actor {
    pub(in crate::transport) fn stonedun_prepare_admitted_collector(
        &mut self, admission: ReadAdmission, proposal: &StonedunProposal,
        cancel: &CancellationToken,
    ) -> Result<AttemptKey, Error> {
        if self.stonedun_battle.active.is_some() || cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Error::before(Cause::ScopeChanged));
        }
        self.drain_scope_input().map_err(|failure| Error::before(failure.cause))?;
        admission.recheck().map_err(|_| Error::before(Cause::ScopeChanged))?;
        let (execution, saved, account) = admission.original_selection()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        if proposal.command() != StonedunCommand::Challenge || proposal.required_gold() != 0
            || saved.options().saved_values() != proposal.evidence()["originalOptions"]
            || saved.options().saved_values()["do_challenge"] != true
            || saved.options().saved_values()["dry_run"] != false
        { return Err(Error::before(Cause::ScopeChanged)); }
        let role = admission.role().clone();
        let data = self.latest_role.as_ref()
            .and_then(|packet| complete_native_packet(&self.codec, packet).ok())
            .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
        if data["rid"].as_u64() != Some(u64::from(role.rid))
            || data["srv_id"].as_str() != Some(role.server_id.as_str())
            || data["name"].as_str() != Some(role.name.as_str())
        { return Err(Error::before(Cause::ScopeChanged)); }
        let (_, clock) = admission.check_control_actor(
            &self.codec, self.session_nonce, self.latest_role.as_ref(),
            self.native_clock.as_ref(), self.activity_epoch.load(Ordering::SeqCst),
        ).map_err(Error::before)?;
        send_shape(&self.codec, 13031).map_err(|_| Error::before(Cause::InvalidPacket))?;
        let request_body = self.codec.encode(13031, &proposal.request_values())
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        if request_body.len() != 4 { return Err(Error::before(Cause::InvalidPacket)); }
        let scope = admission.original_scope().map_err(|_| Error::before(Cause::ScopeChanged))?;
        let constraints = admission.original_constraints().map_err(|_| Error::before(Cause::ScopeChanged))?;
        let deadline = admission.deadline().map_err(Error::before)?;
        let source = Source {
            execution, saved:saved.clone(), account,
            account_name:saved.account().into(), channel:saved.channel().into(), role,
        };
        let seal = Arc::new(Seal { nonce:self.session_nonce, valid:AtomicBool::new(true) });
        self.stonedun_battle.active = Some(Attempt {
            seal:seal.clone(), source, admitted:Some(admission), scope, constraints, clock,
            cancel:cancel.clone(),
            #[cfg(all(test, windows))]
            arm_floor:self.sequence,
            cursor:self.sequence,
            history:Vec::new(), bytes:0, request_body,
            #[cfg(all(test, windows))]
            stage:proposal.stage().id(),
            wire_floor:None, wire_written:false, ack:None, before_ack:Vec::new(),
            initialization:None, result:None, result_taken:false, wave:None, action_count:None,
            events:BTreeMap::new(), pending:None, ready_confirmed:false, controls:Vec::new(),
            deadline, progress_at:Instant::now(), failure:None,
        });
        Ok(AttemptKey(seal))
    }

    pub(in crate::transport) fn stonedun_release_original_collector(&mut self) {
        if self.stonedun_battle.active.as_ref().is_some_and(|state| state.admitted.is_some()) {
            if let Some(state) = self.stonedun_battle.active.take() {
                state.seal.valid.store(false, Ordering::SeqCst);
            }
        }
    }
}

impl CapturedBattle {
    pub(in crate::transport) fn original_result_packet(
        &self, actor: &Actor, key: &AttemptKey,
    ) -> Result<Packet, Error> {
        self.check_original(actor, key)?;
        // The returned Packet retains the original body/tail Arc. The action's
        // sealed result witness owns it before the transient collector is freed.
        Ok(self.result.clone())
    }
}
