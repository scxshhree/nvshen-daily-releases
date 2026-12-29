use super::*;
use crate::{
    accounts::NewAccount,
    dispatch_plan::Entry,
    economic_callers::dispatch_plan::receipts::fixture::imported,
    login::{auth::AdmittedSourceGuard, Channel},
};
use std::sync::Arc;
use tokio::net::TcpListener;

#[tokio::test]
async fn care32_queued_probe_login_stages_recheck_settings_and_cancel_after_actor_wait_without_wire(
) {
    for cancelled in [false, true] {
        for next in [1110, 10102, 10300] {
            let input = imported(json!({"max_orders":1}), Entry::Maintenance);
            let role = input.saved.role().clone();
            let accounts =
                crate::accounts::Store::new(input.destination.path().join("accounts.json"));
            let mut row = NewAccount::temporary(
                "account".into(),
                "queued-source-password".into(),
                Channel::Gjx,
            );
            row.binding = Some((&role).into());
            let saved = accounts.add(None, row).unwrap();
            let selected = accounts
                .select_batch(saved.revision.as_deref(), &[saved.accounts[0].id.clone()])
                .unwrap();
            let guard = selected.guard_for(&saved.accounts[0].id).unwrap().unwrap();
            let prepared = input
                .execution
                .preflight_dispatch_read("account", "gjx", &role, Entry::Maintenance)
                .unwrap()
                .bind_account_guard(Some(guard.clone()))
                .unwrap();
            let coordinator_cancel = CancellationToken::new();
            let source = AdmittedSourceGuard::queue_fixture(
                input.execution.clone(),
                prepared,
                coordinator_cancel.clone(),
            )
            .unwrap();
            let codec = Arc::new(Codec::new(crate::PROTOCOL).unwrap());
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let session = Arc::new(
                Session::connect_with_heartbeat(
                    listener.local_addr().unwrap(),
                    codec.clone(),
                    &CancellationToken::new(),
                    Duration::from_secs(600),
                )
                .await
                .unwrap(),
            );
            let (mut peer, _) = listener.accept().await.unwrap();
            let mut preamble = vec![0; PREAMBLE.len()];
            peer.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, PREAMBLE);
            let first_session = session.clone();
            let read = tokio::spawn(async move {
                first_session
                    .request_raw(
                        RequestSpec {
                            command: 1199,
                            expected: 1199,
                            effect: Effect::ReadOnly,
                            timeout: Duration::from_secs(10),
                        },
                        vec![],
                        &CancellationToken::new(),
                    )
                    .await
            });
            let signed_size = peer.read_u32().await.unwrap();
            assert_eq!(peer.read_u16().await.unwrap(), 1197);
            let mut signed = vec![0; signed_size as usize - 2];
            peer.read_exact(&mut signed).await.unwrap();
            let size = peer.read_u32().await.unwrap();
            assert_eq!(peer.read_u16().await.unwrap(), 1199);
            let mut body = vec![0; size as usize - 2];
            peer.read_exact(&mut body).await.unwrap();
            let original = session.clone();
            let queued_guard = guard.clone();
            let queued_source = source.clone();
            let body = codec
                .encode(
                    next,
                    &match next {
                        1110 => json!({"args":[{"key":"account","val":"account"}]}),
                        10102 => json!({"rid":role.rid,"srv_id":role.server_id}),
                        _ => json!({}),
                    },
                )
                .unwrap();
            let queued = tokio::spawn(async move {
                original
                    .request_admitted_account_stage(
                        RequestSpec {
                            command: next,
                            expected: if next == 10300 { 10302 } else { next },
                            effect: if next == 10102 {
                                Effect::Mutation
                            } else {
                                Effect::ReadOnly
                            },
                            timeout: Duration::from_secs(10),
                        },
                        body,
                        None,
                        &CancellationToken::new(),
                        Some(&queued_guard),
                        Some(&queued_source),
                    )
                    .await
            });
            tokio::time::timeout(Duration::from_secs(10), async {
                while session.messages.capacity() == 16 {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            if cancelled {
                coordinator_cancel.cancel();
            } else {
                let settings = crate::settings::Store::new(
                    input.destination.path().join("settings.protected"),
                );
                let saved = settings.snapshot().unwrap();
                let mut care = saved.care;
                care["dispatch"]["max_orders"] = json!(1);
                settings
                    .save_care(saved.revision.as_deref(), None, care)
                    .unwrap();
            }
            guard.recheck().unwrap();
            assert!(source.recheck().is_err());
            let body = codec::encode_fields(
                &codec.schema.recv["1199"],
                &json!({"time":1_793_621_877u32}),
                0,
            )
            .unwrap();
            peer.write_all(&codec::frame(1199, &body).unwrap())
                .await
                .unwrap();
            read.await.unwrap().unwrap();
            let error = queued.await.unwrap().unwrap_err();
            assert_eq!(
                error.cause,
                if cancelled {
                    Cause::Cancelled
                } else {
                    Cause::ScopeChanged
                }
            );
            session.close().await;
            let mut byte = [0];
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(10), peer.read(&mut byte))
                    .await
                    .unwrap()
                    .unwrap(),
                0
            );
            assert!(!input
                .destination
                .path()
                .join("free-rewards-v1.sqlite3")
                .exists());
        }
    }
}
