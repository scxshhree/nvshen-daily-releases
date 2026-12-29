//! Fixed readonly confirmation after an original claim or idle ACK.
use super::{Engine, NativeClockUse, Value};
use crate::{
    run_scope::{Constraints, RunScope, SendGuard},
    transport::{Effect, Packet, RequestSpec},
};
use std::{sync::Arc, time::Duration};

pub(super) struct ResultReader<'a, 'b> {
    engine: &'a Engine<'b>,
    scope: &'a RunScope,
    constraints: Constraints,
    phase: Option<Arc<crate::transport::dispatch_actor_read::PhaseGuard>>,
}

impl<'a, 'b> ResultReader<'a, 'b> {
    pub(super) fn after_ack(
        engine: &'a Engine<'b>,
        scope: &'a RunScope,
        constraints: &Constraints,
    ) -> Result<Self, String> {
        let phase = engine.dispatch_guard.as_ref()
            .map(|phase| phase.result_reader().map(Arc::new)).transpose()?;
        let reader = Self {
            engine, scope,
            constraints: constraints.for_dispatch_result(phase.clone())?,
            phase,
        };
        reader.check()?;
        Ok(reader)
    }

    pub(super) fn check(&self) -> Result<(), String> {
        if let Some(phase) = &self.phase {
            phase.check_result_custody(self.engine.session)?;
        }
        if let Some(lock)=&self.engine.joint_idle_lock{let step=self.engine.daily.as_ref().ok_or("Original idle result Step lost")?.step();lock.check_ownership(step.rid(),step.server())?;}
        crate::login::legacy_process::ensure_absent()?;
        if self.engine.cancel.is_cancelled() || !self.engine.session.is_connected() {
            return Err("Original reward result connection ended".into());
        }
        Ok(())
    }

    pub(super) async fn guard(&self) -> Result<SendGuard, String> {
        self.check()?;
        let clock = self.engine.session
            .observe_clock_for(self.engine.cancel, NativeClockUse::MutationPreparation)
            .await.map_err(|cause| cause.to_string())?;
        self.check()?;
        self.engine.retain_clock(clock)?;
        self.scope.prepare(self.engine.session, &self.constraints, self.engine.cancel)
            .await.map_err(|cause| cause.to_string())
    }

    async fn read(&self, command: u16) -> Result<Packet, String> {
        self.guard().await?;
        let packet = self.engine.session.request(
            &self.engine.codec,
            RequestSpec {
                command, expected: command, effect: Effect::ReadOnly,
                timeout: Duration::from_secs(6),
            },
            &serde_json::json!({}), self.engine.cancel,
        ).await.map_err(|cause| cause.to_string())?;
        self.check()?;
        if !packet.tail.is_empty() {
            return Err("Original reward result frame has trailing bytes".into());
        }
        if let Some(track)=&self.engine.daily{track.observe(&self.engine.codec,&packet)?;}
        Ok(packet)
    }

    pub(super) async fn idle_pool(&self) -> Result<Value, String> {
        self.read(13017).await?.data.ok_or("Original idle result is incomplete".into())
    }

    pub(super) async fn dispatch_list(
        &self,
    ) -> Result<super::dispatch_claim_native::Quote, String> {
        self.guard().await?;
        let quote = super::dispatch_claim_native::read(self.engine.session, self.engine.cancel).await?;
        self.check()?;
        Ok(quote)
    }
}
