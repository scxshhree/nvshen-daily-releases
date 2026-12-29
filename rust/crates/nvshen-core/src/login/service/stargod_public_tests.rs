//! Actual public Controller -> original LoginService Context/Admission -> Session/TCP.
//! All HTTP policy/license responses and credentials are freshly synthetic. UNRUN.
#![cfg(windows)]
use super::*;
use crate::{
    accounts::{self, Binding, NewAccount},
    codec::{self, Codec, Field},
    login::{
        auth::{scripted, AuthClient},
        directory::{Directory, IdentityMode},
        gateway::{Discovery, Role},
        lease::Lease,
        recovery::Recovery,
        Channel, Credentials,
    },
    stargod::{
        domain::{self, Equipment, Layout, LibraryRow, Parts},
        public::{Controller, Input},
        receipts::{self, Status},
    },
    transport::{Session, PREAMBLE},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Notify,
};
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    MissingAck,
    PauseAfterAck,
}
struct World {
    layout: Layout,
    library: Vec<LibraryRow>,
    writes: Vec<[u32; 3]>,
    commands: Vec<u16>,
    pending_before_each_write: usize,
}
impl World {
    fn new(quota: bool) -> Self {
        let mut layout = Layout::from([(
            10,
            Parts {
                ordinary: BTreeMap::from([(1, 1), (2, 2), (3, 3)]),
                extension: BTreeMap::new(),
            },
        )]);
        if quota {
            layout.insert(
                20,
                Parts {
                    ordinary: BTreeMap::from([(5, 38)]),
                    extension: BTreeMap::new(),
                },
            );
        }
        Self {
            layout,
            library: [1, 2, 3, 9, 14, 18, 38]
                .into_iter()
                .map(|fish| LibraryRow {
                    fish_id: fish,
                    star: if quota && fish == 38 { 1 } else { 5 },
                    wear_num: 0,
                })
                .collect(),
            writes: Vec::new(),
            commands: Vec::new(),
            pending_before_each_write: 0,
        }
    }
    fn equipment(&self) -> Equipment {
        Equipment {
            list: self
                .layout
                .iter()
                .map(|(id, parts)| domain::Wearer {
                    partner_id: *id,
                    fishing_list: parts
                        .ordinary
                        .iter()
                        .map(|(slot, fish)| domain::Slot {
                            slot_id: *slot,
                            fish_id: *fish,
                        })
                        .collect(),
                    fishing_ext_list: parts
                        .extension
                        .iter()
                        .map(|(slot, fish)| domain::Slot {
                            slot_id: *slot,
                            fish_id: *fish,
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}
fn defaults(fields: &[Field]) -> Value {
    Value::Object(
        fields
            .iter()
            .map(|field| {
                (
                    field.name.clone(),
                    match field.kind.as_str() {
                        "string" => json!(""),
                        "array" => json!([]),
                        _ => json!(0),
                    },
                )
            })
            .collect(),
    )
}
fn frame(codec: &Codec, command: u16, value: Value) -> Vec<u8> {
    codec::frame(
        command,
        &codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
    )
    .unwrap()
}
async fn request(peer: &mut TcpStream) -> Option<(u16, Value)> {
    let mut size = [0; 4];
    if peer.read_exact(&mut size).await.is_err() {
        return None;
    }
    let length = u32::from_be_bytes(size) as usize;
    assert!((2..=4 * 1024 * 1024).contains(&length));
    let mut body = vec![0; length];
    if peer.read_exact(&mut body).await.is_err() {
        return None;
    }
    let command = u16::from_be_bytes(body[..2].try_into().unwrap());
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let fields = &codec.schema.send[&command.to_string()];
    let mut position = 0;
    let value = codec::decode_fields(fields, &body[2..], &mut position, 0).unwrap();
    assert_eq!(position, body.len() - 2);
    Some((command, value))
}
fn pending_receipt(source: &Path) -> receipts::Receipt {
    pending_receipt_bytes(source).0
}
fn pending_receipt_bytes(source: &Path) -> (receipts::Receipt, Vec<u8>) {
    let root = source.join("stargod_equipment_receipts");
    let identity = domain::Identity(7, "ns_300".into());
    let mut found = Vec::new();
    for folder in std::fs::read_dir(root).unwrap() {
        for file in std::fs::read_dir(folder.unwrap().path()).unwrap() {
            let file = file.unwrap();
            if file.path().extension().is_some_and(|v| v == "json") {
                let raw = std::fs::read(file.path()).unwrap();
                let record = receipts::parse(&raw, &identity).unwrap();
                if record.blocks() {
                    found.push((record, raw));
                }
            }
        }
    }
    assert_eq!(found.len(), 1);
    let (receipt, raw) = found.remove(0);
    assert!(receipt.attempted > receipt.confirmed);
    (receipt, raw)
}
async fn serve(
    mut peer: TcpStream,
    world: Arc<Mutex<World>>,
    source: PathBuf,
    fault: Fault,
    written: Arc<Notify>,
    release: Arc<Notify>,
) {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut preamble = vec![0; PREAMBLE.len()];
    peer.read_exact(&mut preamble).await.unwrap();
    assert_eq!(&preamble, PREAMBLE);
    let mut role = defaults(&codec.schema.recv["10301"]);
    role["rid"] = json!(7);
    role["srv_id"] = json!("ns_300");
    role["name"] = json!("Fixture");
    role["lev"] = json!(80);
    peer.write_all(&frame(&codec, 10301, role)).await.unwrap();
    let mut first = true;
    while let Some((command, value)) = request(&mut peer).await {
        if command == 1197 {
            continue;
        }
        world.lock().unwrap().commands.push(command);
        let response = match command {
            1199 => {
                let time = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_secs();
                json!({"time":time})
            }
            11000 => {
                let fields = codec.schema.recv["11000"]
                    .iter()
                    .find(|f| f.name == "partners")
                    .unwrap();
                let partners: Vec<_> = [10, 20]
                    .into_iter()
                    .map(|id| {
                        let mut row = defaults(&fields.fields);
                        row["partner_id"] = json!(id);
                        row["bid"] = json!(10001);
                        row["star"] = json!(13);
                        row["power"] = json!(if id == 10 { 1000 } else { 100 });
                        row
                    })
                    .collect();
                json!({"sort_type":0,"num":27000,"buy_num":0,"partners":partners})
            }
            31600 => {
                let world = world.lock().unwrap();
                let mut value = defaults(&codec.schema.recv["31600"]);
                value["list"] = json!(world
                    .library
                    .iter()
                    .map(|row| {
                        let count = world
                            .layout
                            .values()
                            .filter(|parts| {
                                parts
                                    .ordinary
                                    .values()
                                    .chain(parts.extension.values())
                                    .any(|fish| *fish == u32::from(row.fish_id))
                            })
                            .count();
                        json!({"fish_id":row.fish_id,"star":row.star,"wear_num":count})
                    })
                    .collect::<Vec<_>>());
                value
            }
            31604 => json!(world.lock().unwrap().equipment()),
            31626 => {
                let world = world.lock().unwrap();
                let id = value["partner_id"].as_u64().unwrap() as u32;
                let parts = world.layout.get(&id).cloned().unwrap_or_default();
                let rows = |slots: &BTreeMap<u8, u32>| {
                    slots.iter().map(|(slot,fish)|json!({"slot_id":slot,"fish_id":fish,"star":world.library.iter().find(|row|u32::from(row.fish_id)==*fish).unwrap().star})).collect::<Vec<_>>()
                };
                json!({"rid":7,"srv_id":"ns_300","partner_id":id,"fishing_list":rows(&parts.ordinary),"fishing_ext_list":rows(&parts.extension)})
            }
            20030 => json!({"is_in_combat":0}),
            31607 => {
                let receipt = pending_receipt(&source);
                let operation = [
                    value["partner_id"].as_u64().unwrap() as u32,
                    value["slot_id"].as_u64().unwrap() as u32,
                    value["fish_id"].as_u64().unwrap() as u32,
                ];
                {
                    let mut world = world.lock().unwrap();
                    if operation[2] != 0 {
                        let star = world
                            .library
                            .iter()
                            .find(|row| u32::from(row.fish_id) == operation[2])
                            .unwrap()
                            .star;
                        let capacity = domain::Rules::bundled()
                            .unwrap()
                            .capacity(operation[2] as u16, star)
                            .unwrap() as usize;
                        let wearers = world
                            .layout
                            .values()
                            .filter(|parts| {
                                parts
                                    .ordinary
                                    .values()
                                    .chain(parts.extension.values())
                                    .any(|fish| *fish == operation[2])
                            })
                            .count();
                        assert!(capacity==0||wearers<capacity,"native wearer quota must remain available even for another copy on the same partner");
                    }
                    world.pending_before_each_write += 1;
                    world.writes.push(operation);
                    world.layout = domain::changed(&world.layout, operation).unwrap();
                    assert_eq!(
                        receipt.states.last().unwrap(),
                        &domain::canonical(&world.layout)
                    );
                }
                if first && fault == Fault::MissingAck {
                    break;
                }
                let reply =
                    json!({"code":1,"msg":"fixture","fish_id":operation[2],"slot_id":operation[1]});
                peer.write_all(&frame(&codec, 31607, reply)).await.unwrap();
                if first && fault == Fault::PauseAfterAck {
                    written.notify_one();
                    release.notified().await;
                }
                first = false;
                continue;
            }
            _ => panic!("Unexpected command outside star-god equipment route: {command}"),
        };
        if peer
            .write_all(&frame(&codec, command, response))
            .await
            .is_err()
        {
            break;
        }
    }
}
fn policy() -> scripted::Transport {
    let mut license = reqwest::Url::parse("https://docs.qq.com/dop-api/opendoc").unwrap();
    license.query_pairs_mut().extend_pairs([
        ("u", ""),
        ("id", "DT0pmaG1pUVJqcmNy"),
        ("normal", "1"),
        ("outformat", "1"),
        ("noEscape", "1"),
        ("commandsFormat", "1"),
        ("doc_chunk_version", "3"),
        ("preview_token", ""),
        ("doc_chunk_flag", "1"),
        ("callback", "cb"),
        ("xsrf", ""),
    ]);
    let policy_response = || scripted::Response {
        url: "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json".into(),
        status: 200,
        body: include_str!("../../../../../data/published-update-policy.json").into(),
    };
    let mut responses = vec![policy_response(), scripted::Response {
        url: license.to_string(), status: 200,
        body: json!({"enabled":true,"allow":[[7,"ns_300"]],"deny":[],"expire":"","unknown_policy":"reject","deny_policy":"reject"}).to_string(),
    }];
    // Every public action rechecks the signed version. The original license
    // cache remains valid for300s; later actions consume policy replies only.
    responses.extend((0..32).map(|_| policy_response()));
    scripted::Transport::new(responses)
}
struct Fixture {
    root: tempfile::TempDir,
    source: PathBuf,
    settings: crate::settings::Store,
    account_path: PathBuf,
    world: Arc<Mutex<World>>,
}
impl Fixture {
    fn new(quota: bool) -> Self {
        Self::with_workspace(quota, false)
    }
    fn with_workspace(quota: bool, local: bool) -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("legacy");
        let settings = crate::settings::Store::new(root.path().join("settings.protected"));
        if local {
            settings.create_local_workspace(None).unwrap();
        } else {
            std::fs::create_dir(&source).unwrap();
            std::fs::write(source.join("task_params.json"), b"{}").unwrap();
            std::fs::write(
                source.join("stargod_equipment_cfg.json"),
                include_bytes!("../../stargod/rules.json"),
            )
            .unwrap();
            settings.import_folder(None, &source).unwrap();
        }
        let account_path = root.path().join("accounts.protected");
        let account_store = accounts::Store::new(account_path.clone());
        let mut row = NewAccount::temporary(
            "stargod-fixture".into(),
            "synthetic-password".into(),
            Channel::Gjx,
        );
        row.binding = Some(Binding {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
        });
        account_store.add(None, row).unwrap();
        Self {
            root,
            source,
            settings,
            account_path,
            world: Arc::new(Mutex::new(World::new(quota))),
        }
    }
    async fn service(
        &self,
        fault: Fault,
    ) -> (
        Arc<LoginService>,
        tokio::task::JoinHandle<()>,
        Arc<Notify>,
        Arc<Notify>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let world = self.world.clone();
        let source = self.source.clone();
        let written = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let (w, r) = (written.clone(), release.clone());
        let server = tokio::spawn(async move {
            let (peer, _) = listener.accept().await.unwrap();
            serve(peer, world, source, fault, w, r).await
        });
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap();
        let account_store = accounts::Store::new(self.account_path.clone());
        let saved = account_store.snapshot().unwrap();
        let selected = account_store
            .select_batch(saved.revision.as_deref(), &[saved.accounts[0].id.clone()])
            .unwrap();
        let guard = selected.guard_for(&saved.accounts[0].id).unwrap().unwrap();
        let lease_root = self.root.path().join("leases");
        let account_lease = Lease::account(&lease_root, "stargod-fixture", Channel::Gjx).unwrap();
        let role_lease = Lease::role(&lease_root, 7, "ns_300").unwrap();
        let mut service = LoginService::with_lease_root(lease_root).unwrap();
        service.client = AuthClient::with_scripted(policy()).unwrap();
        let role = Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        };
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "fixture-code".into(),
                "fixture-token".into(),
                false,
            )
            .unwrap(),
            account: Zeroizing::new("stargod-fixture".into()),
            password: Zeroizing::new("synthetic-password".into()),
            channel: Channel::Gjx,
            account_guard: Some(guard),
            directory: Directory {
                servers: BTreeMap::new(),
                origin: "http://127.0.0.1".into(),
                salt: Zeroizing::new("fixture-salt".into()),
                identity_mode: IdentityMode::MappedIdentity,
            },
            discovery: Discovery::scripted_role(role.clone()),
            session: Some(session),
            selected: Some(role),
            assets: None,
            activities: None,
            activity_details: Default::default(),
            generation: 7,
            _account_lease: account_lease,
            role_lease: Some(role_lease),
            recovery: Recovery::default(),
        });
        (Arc::new(service), server, written, release)
    }
    async fn opened(&self, controller: &Controller, service: &LoginService) -> String {
        let snapshot = self.settings.snapshot().unwrap();
        let opened = controller
            .open(
                service,
                &self.settings,
                "main",
                snapshot.revision.as_deref(),
            )
            .await
            .unwrap();
        controller
            .unlock_fixture(service, &self.settings, "main", &opened.handle)
            .await
            .unwrap();
        opened.handle
    }
}
fn input(quota: bool) -> Input {
    Input {
        partner: 10,
        rows: if quota {
            [[38, 8], [0, 0], [0, 0], [0, 0]]
        } else {
            [[38, 3], [14, 2], [18, 2], [9, 1]]
        },
        release: quota,
    }
}

#[tokio::test]
async fn public_stargod_original_context_tcp_four_combinations_apply_and_restore_durable() {
    let f = Fixture::new(false);
    let original = f.world.lock().unwrap().layout.clone();
    let (service, peer, _, _) = f.service(Fault::None).await;
    let controller = Controller::default();
    let handle = f.opened(&controller, &service).await;
    let catalog = controller
        .query(&service, &f.settings, "main", &handle)
        .await
        .unwrap();
    assert_eq!(catalog.fish.len(), 7);
    let preview = controller
        .preview(&service, &f.settings, "main", &handle, input(false))
        .await
        .unwrap();
    assert_eq!(
        preview.layout.iter().map(|row| row[1]).collect::<Vec<_>>(),
        vec![38, 38, 38, 14, 14, 18, 18, 9]
    );
    let applied = controller
        .apply(&service, &f.settings, "main", &handle, &preview.preview_id)
        .await
        .unwrap();
    assert!(controller
        .apply(&service, &f.settings, "main", &handle, &preview.preview_id)
        .await
        .is_err());
    let receipts = controller
        .receipts(&service, &f.settings, "main", &handle)
        .await
        .unwrap();
    assert_eq!(receipts[0].status, "applied");
    controller
        .restore(&service, &f.settings, "main", &handle, &applied.receipt_id)
        .await
        .unwrap();
    assert_eq!(
        controller
            .receipts(&service, &f.settings, "main", &handle)
            .await
            .unwrap()[0]
            .status,
        "restored"
    );
    assert_eq!(f.world.lock().unwrap().layout, original);
    controller.close("main", &handle).await.unwrap();
    service.disconnect().await;
    peer.await.unwrap();
    let world = f.world.lock().unwrap();
    assert_eq!(world.writes.len(), world.pending_before_each_write);
    assert!(world.writes.len() > 20);
    assert!(
        world
            .commands
            .iter()
            .filter(|command| **command == 31604)
            .count()
            >= world.writes.len()
    );
    assert!(
        world
            .commands
            .iter()
            .filter(|command| **command == 31626)
            .count()
            >= 2
    );
}
#[tokio::test]
async fn public_stargod_original_context_tcp_eight_copies_temporarily_release_and_return() {
    eight_copies_temporarily_release_and_return(false).await;
}
#[tokio::test]
async fn public_stargod_local_workspace_bundled_rules_eight_copies_and_restore() {
    eight_copies_temporarily_release_and_return(true).await;
}
async fn eight_copies_temporarily_release_and_return(local: bool) {
    let f = Fixture::with_workspace(true, local);
    let rule = f.source.join("stargod_equipment_cfg.json");
    assert_eq!(rule.exists(), !local);
    let original = f.world.lock().unwrap().layout.clone();
    let (service, peer, _, _) = f.service(Fault::None).await;
    let controller = Controller::default();
    let handle = f.opened(&controller, &service).await;
    let preview = controller
        .preview(&service, &f.settings, "main", &handle, input(true))
        .await
        .unwrap();
    assert_eq!(preview.temporary, vec![[20, 5]]);
    let applied = controller
        .apply(&service, &f.settings, "main", &handle, &preview.preview_id)
        .await
        .unwrap();
    assert_eq!(
        f.world.lock().unwrap().layout[&10]
            .ordinary
            .values()
            .filter(|fish| **fish == 38)
            .count(),
        8
    );
    assert_eq!(f.world.lock().unwrap().layout[&20], original[&20]);
    controller
        .restore(&service, &f.settings, "main", &handle, &applied.receipt_id)
        .await
        .unwrap();
    assert_eq!(f.world.lock().unwrap().layout, original);
    let receipts = controller.receipts(&service, &f.settings, "main", &handle).await.unwrap();
    assert_eq!(receipts[0].id, applied.receipt_id);
    assert_eq!(receipts[0].status, "restored");
    assert_eq!(rule.exists(), !local);
    service.disconnect().await;
    peer.await.unwrap();
}
#[tokio::test]
async fn public_stargod_missing_ack_restart_blocks_new_apply_and_explicit_restore_no_duplicate() {
    let f = Fixture::new(false);
    let original = f.world.lock().unwrap().layout.clone();
    let (service, peer, _, _) = f.service(Fault::MissingAck).await;
    let controller = Controller::default();
    let handle = f.opened(&controller, &service).await;
    let preview = controller
        .preview(&service, &f.settings, "main", &handle, input(false))
        .await
        .unwrap();
    assert!(controller
        .apply(&service, &f.settings, "main", &handle, &preview.preview_id)
        .await
        .is_err());
    service.disconnect().await;
    peer.await.unwrap();
    assert_eq!(f.world.lock().unwrap().writes.len(), 1);
    drop(controller);
    drop(service);
    let (_, original_pending) = pending_receipt_bytes(&f.source);
    let rule = f.source.join("stargod_equipment_cfg.json");
    std::fs::remove_file(&rule).unwrap();
    let (service, peer, _, _) = f.service(Fault::None).await;
    let controller = Controller::default();
    let handle = f.opened(&controller, &service).await;
    let rows = controller
        .receipts(&service, &f.settings, "main", &handle)
        .await
        .unwrap();
    assert_eq!(rows[0].status, "pending");
    let preview = controller
        .preview(&service, &f.settings, "main", &handle, input(false))
        .await
        .unwrap();
    assert!(controller
        .apply(&service, &f.settings, "main", &handle, &preview.preview_id)
        .await
        .is_err());
    assert_eq!(f.world.lock().unwrap().writes.len(), 1);
    assert_eq!(pending_receipt_bytes(&f.source).1, original_pending);
    controller
        .restore(&service, &f.settings, "main", &handle, &rows[0].id)
        .await
        .unwrap();
    assert!(!rule.exists());
    assert_eq!(f.world.lock().unwrap().layout, original);
    assert_eq!(
        f.world
            .lock()
            .unwrap()
            .writes
            .iter()
            .filter(|op| **op == [10, 1, 0])
            .count(),
        1
    );
    service.disconnect().await;
    peer.await.unwrap();
}
#[tokio::test]
async fn public_stargod_close_after_ack_revokes_original_admission_and_stops_second_write() {
    let f = Arc::new(Fixture::new(false));
    let (service, peer, written, release) = f.service(Fault::PauseAfterAck).await;
    let controller = Arc::new(Controller::default());
    let handle = f.opened(&controller, &service).await;
    let preview = controller
        .preview(&service, &f.settings, "main", &handle, input(false))
        .await
        .unwrap();
    let (c, s, fx, h) = (
        controller.clone(),
        service.clone(),
        f.clone(),
        handle.clone(),
    );
    let running = tokio::spawn(async move {
        c.apply(&s, &fx.settings, "main", &h, &preview.preview_id)
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), written.notified())
        .await
        .unwrap();
    controller.close("main", &handle).await.unwrap();
    release.notify_one();
    assert!(running.await.unwrap().is_err());
    assert_eq!(f.world.lock().unwrap().writes.len(), 1);
    assert_eq!(pending_receipt(&f.source).status, Status::Pending);
    service.disconnect().await;
    peer.await.unwrap();
}
#[tokio::test]
async fn public_stargod_handles_own_webview_reopen_is_locked_and_dtos_carry_no_authority() {
    let f = Fixture::new(false);
    let (service, peer, _, _) = f.service(Fault::None).await;
    let controller = Controller::default();
    let handle = f.opened(&controller, &service).await;
    assert!(controller
        .query(&service, &f.settings, "other-webview", &handle)
        .await
        .is_err());
    assert!(controller.close("other-webview", &handle).await.is_err());
    assert!(serde_json::from_value::<Input>(
        json!({"partner":10,"rows":[[38,8],[0,0],[0,0],[0,0]],"release":false,"grant":true})
    )
    .is_err());
    let opened = controller
        .open(
            &service,
            &f.settings,
            "main",
            f.settings.snapshot().unwrap().revision.as_deref(),
        )
        .await
        .unwrap();
    assert!(!opened.unlocked);
    assert!(controller
        .query(&service, &f.settings, "main", &opened.handle)
        .await
        .is_err());
    assert!(controller
        .query(&service, &f.settings, "main", &handle)
        .await
        .is_err());
    assert!(f.world.lock().unwrap().writes.is_empty());
    service.disconnect().await;
    peer.await.unwrap();
}
#[tokio::test]
async fn public_stargod_late_unlock_cannot_authorize_changed_original_role() {
    let f = Arc::new(Fixture::new(false));
    let (service, peer, _, _) = f.service(Fault::None).await;
    let controller = Arc::new(Controller::default());
    let handle = f.opened(&controller, &service).await;
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let (c, s, fx, h, e, r) = (
        controller.clone(),
        service.clone(),
        f.clone(),
        handle.clone(),
        entered.clone(),
        release.clone(),
    );
    let running = tokio::spawn(async move {
        c.unlock_fixture_wait(&s, &fx.settings, "main", &h, &e, &r)
            .await
    });
    entered.notified().await;
    service
        .context
        .lock()
        .await
        .as_mut()
        .unwrap()
        .selected
        .as_mut()
        .unwrap()
        .rid = 8;
    release.notify_one();
    assert!(running.await.unwrap().is_err());
    assert!(controller
        .preview(&service, &f.settings, "main", &handle, input(false))
        .await
        .is_err());
    assert!(f.world.lock().unwrap().writes.is_empty());
    service.disconnect().await;
    peer.await.unwrap();
}

#[tokio::test]
async fn public_stargod_closed_window_late_grant_never_unlocks_reopened_handle() {
    let f = Arc::new(Fixture::new(false));
    let (service, peer, _, _) = f.service(Fault::None).await;
    let controller = Arc::new(Controller::default());
    let handle = f.opened(&controller, &service).await;
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let (c, s, fx, h, e, r) = (
        controller.clone(),
        service.clone(),
        f.clone(),
        handle.clone(),
        entered.clone(),
        release.clone(),
    );
    let running = tokio::spawn(async move {
        c.unlock_fixture_wait(&s, &fx.settings, "main", &h, &e, &r)
            .await
    });
    entered.notified().await;
    controller.close("main", &handle).await.unwrap();
    let reopened = controller
        .open(
            &service,
            &f.settings,
            "main",
            f.settings.snapshot().unwrap().revision.as_deref(),
        )
        .await
        .unwrap();
    release.notify_one();
    assert!(running.await.unwrap().is_err());
    assert!(controller
        .query(&service, &f.settings, "main", &reopened.handle)
        .await
        .is_err());
    assert!(f.world.lock().unwrap().writes.is_empty());
    service.disconnect().await;
    peer.await.unwrap();
}

#[tokio::test]
async fn public_stargod_owner_close_revokes_original_waiting_unlock_and_keeps_other_webview_independent() {
    let f=Arc::new(Fixture::new(false));let(service,peer,_,_)=f.service(Fault::None).await;let controller=Arc::new(Controller::default());
    let handle=f.opened(&controller,&service).await;let revision=f.settings.snapshot().unwrap().revision;
    let other=controller.open(&service,&f.settings,"second-webview",revision.as_deref()).await.unwrap();
    controller.unlock_fixture(&service,&f.settings,"second-webview",&other.handle).await.unwrap();
    let entered=Arc::new(Notify::new());let release=Arc::new(Notify::new());
    let(c,s,fx,h,e,r)=(controller.clone(),service.clone(),f.clone(),handle.clone(),entered.clone(),release.clone());
    let waiting=tokio::spawn(async move{c.unlock_fixture_wait(&s,&fx.settings,"main",&h,&e,&r).await});
    entered.notified().await;controller.close_owner("main").await;release.notify_one();
    assert!(waiting.await.unwrap().is_err());assert!(controller.preview(&service,&f.settings,"main",&handle,input(false)).await.is_err());
    let reopened=controller.open(&service,&f.settings,"main",revision.as_deref()).await.unwrap();assert!(!reopened.unlocked);
    assert!(controller.query(&service,&f.settings,"main",&reopened.handle).await.unwrap_err().contains("请先完成本次云端密码验证"));
    let preview=controller.preview(&service,&f.settings,"second-webview",&other.handle,input(false)).await.unwrap();
    assert_eq!(preview.partner,10);assert_eq!(preview.layout.len(),8);assert!(f.world.lock().unwrap().writes.is_empty());
    controller.close_owner("main").await;controller.close_owner("second-webview").await;service.disconnect().await;peer.await.unwrap();
}

#[tokio::test]
async fn public_stargod_equal_byte_protected_settings_replacement_refuses_saved_preview_before_wire(
) {
    let f = Fixture::new(false);
    let (service, peer, _, _) = f.service(Fault::None).await;
    let controller = Controller::default();
    let handle = f.opened(&controller, &service).await;
    let preview = controller
        .preview(&service, &f.settings, "main", &handle, input(false))
        .await
        .unwrap();
    let path = f.root.path().join("settings.protected");
    let raw = std::fs::read(&path).unwrap();
    let replacement = path.with_extension("replacement");
    std::fs::write(&replacement, &raw).unwrap();
    std::fs::rename(&replacement, &path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), raw);
    assert!(controller
        .apply(&service, &f.settings, "main", &handle, &preview.preview_id)
        .await
        .is_err());
    assert!(f.world.lock().unwrap().writes.is_empty());
    service.disconnect().await;
    peer.await.unwrap();
}
