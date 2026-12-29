//! Test-only adapter around the existing actual loopback dispatch invocation.
use super::*;

pub(crate) struct PhaseFixture {
    input: Input,
    invocation: Invocation,
    phase: Arc<PhaseGuard>,
}

impl PhaseFixture {
    pub(crate) fn session(&self) -> &Session { &self.input.session }
    pub(crate) fn scope(&self) -> &RunScope { &self.input.scope }
    pub(crate) fn role(&self) -> &crate::login::gateway::Role {
        self.input.authority.admission.role()
    }
    pub(crate) fn phase(&self) -> Arc<PhaseGuard> { self.phase.clone() }
    pub(crate) fn no_business_files(&self) { self.input.no_business_files(); }
    pub(crate) async fn observation(&self) -> NativeTime {
        self.input.session.observe_clock(&self.input.authority.cancel).await.unwrap()
    }
    pub(crate) async fn close(self) {
        let Self { input, invocation, phase } = self;
        drop(phase);
        drop(invocation);
        input.close().await;
    }
}

pub(crate) async fn phase_fixture() -> PhaseFixture {
    let input = super::input(Entry::Manual, Fault::None).await;
    let invocation = Box::pin(input.session.begin_dispatch_invocation(
        input.authority.admission.clone(), input.rules.clone(), &input.authority.cancel,
    )).await.unwrap();
    invocation.recheck(&input.session).unwrap();
    let phase = Arc::new(invocation.phase_guard().unwrap());
    phase.check(&input.session).unwrap();
    input.no_business_files();
    PhaseFixture { input, invocation, phase }
}
