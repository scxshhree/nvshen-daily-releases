//! A disposable probe login retains its original settings and account selection.
use super::*;
use crate::economic_callers::dispatch_plan::read_admission::PreparedRead;

#[cfg(all(test, windows))]
thread_local! {
    static PUBLISH_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

pub(super) fn before_context_publication() {
    #[cfg(all(test, windows))]
    if let Some(callback) = PUBLISH_HOOK.with(|slot| slot.borrow_mut().take()) {
        callback();
    }
}

impl LoginService {
    pub(crate) async fn connect_caretaker_selected(
        &self,
        selected: crate::accounts::SelectedLogin,
        original: crate::tasks::ExecutionAdmission,
        prepared: PreparedRead,
        cancel: CancellationToken,
    ) -> Result<Snapshot, String> {
        let source = AdmittedSourceGuard::new(original, prepared.clone(), cancel)?;
        selected.recheck().map_err(|error| error.to_string())?;
        let account_guard = selected.guard().ok_or("托管探测缺少原账号库选择")?.clone();
        source.require_original(
            prepared.account(),
            prepared.channel(),
            prepared.role(),
            Some(&account_guard),
        )?;
        let queried = self
            .query_selected_roles_admitted(selected, Some(source.clone()))
            .await?;
        let result = async {
            source.recheck()?;
            let connected = self
                .enter_admitted(
                    queried.generation,
                    prepared.role().rid,
                    prepared.role().server_id.clone(),
                    Some(source.clone()),
                )
                .await?;
            source.recheck()?;
            if !connected.connected
                || connected.selected.as_ref().is_none_or(|role| {
                    role.rid != prepared.role().rid
                        || role.server_id != prepared.role().server_id
                        || role.name != prepared.role().name
                })
            {
                return Err("托管探测未进入原绑定角色".into());
            }
            Ok(connected)
        }
        .await;
        if result.is_err() {
            self.close_caretaker_context(queried.generation, &account_guard)
                .await;
        }
        result
    }

    async fn close_caretaker_context(
        &self,
        generation: u64,
        account_guard: &crate::accounts::AccountGuard,
    ) {
        let mut held = self.context.lock().await;
        if held.as_ref().is_some_and(|context| {
            context.generation == generation
                && context
                    .account_guard
                    .as_ref()
                    .is_some_and(|original| original.same(account_guard))
        }) {
            if let Some(context) = held.take() {
                if let Some(session) = &context.session {
                    session.close().await;
                }
            }
        }
    }
}

#[cfg(all(test, windows))]
#[path = "caretaker_connect_tests.rs"]
mod tests;
