//! Root must compile/run these after integration; no live fixtures or real credentials.
use super::{
    domain::*,
    receipts::{self, Receipt, Status, Store},
    runtime::{self, Native316, Runner},
    Error, Result,
};
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

#[derive(Default)]
struct Hooks {
    writes: Cell<usize>,
    unknown_at: Cell<usize>,
    stop_at: Cell<usize>,
    tamper_at: Cell<usize>,
    detail_wrong: Cell<bool>,
}
struct Fake {
    snapshot: Snapshot,
    layout: Rc<RefCell<Layout>>,
    hooks: Rc<Hooks>,
    receipt_root: PathBuf,
}
impl Native316 for Fake {
    fn current(&self) -> Result<()> {
        if self.hooks.stop_at.get() > 0 && self.hooks.writes.get() >= self.hooks.stop_at.get() {
            return Err(Error::Cancelled);
        }
        Ok(())
    }
    fn identity(&self) -> &Identity {
        &self.snapshot.identity
    }
    async fn snapshot(&mut self) -> Result<Snapshot> {
        self.current()?;
        let mut value = self.snapshot.clone();
        value.equipment = as_equipment(&self.layout.borrow());
        Ok(value)
    }
    async fn equipment(&mut self) -> Result<Layout> {
        self.current()?;
        Ok(self.layout.borrow().clone())
    }
    async fn detail(&mut self, _: u32, _: &Layout) -> Result<()> {
        self.current()?;
        if self.hooks.detail_wrong.get() {
            Err(Error::Mismatch)
        } else {
            Ok(())
        }
    }
    async fn combat_idle(&mut self) -> Result<()> {
        self.current()
    }
    async fn wear(&mut self, operation: Operation) -> Result<()> {
        self.current()?;
        let paths: Vec<_> = walk_json(&self.receipt_root);
        let pending: Vec<_> = paths
            .iter()
            .map(|path| receipts::parse(&std::fs::read(path).unwrap(), self.identity()).unwrap())
            .filter(|row| row.blocks())
            .collect();
        assert_eq!(
            pending.len(),
            1,
            "one durable pending receipt must precede transport handoff"
        );
        let receipt = &pending[0];
        assert!(
            receipt.attempted > receipt.confirmed,
            "pending checkpoint must precede wire"
        );
        let next = changed(&self.layout.borrow(), operation)?;
        *self.layout.borrow_mut() = next;
        self.hooks.writes.set(self.hooks.writes.get() + 1);
        if self.hooks.tamper_at.get() == self.hooks.writes.get() {
            let next = changed(&self.layout.borrow(), [99, 1, 3])?;
            *self.layout.borrow_mut() = next;
        }
        if self.hooks.unknown_at.get() == self.hooks.writes.get() {
            return Err(Error::Unconfirmed);
        }
        Ok(())
    }
}
fn walk_json(path: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for row in std::fs::read_dir(path).unwrap() {
        let row = row.unwrap();
        if row.path().is_dir() {
            out.extend(walk_json(&row.path()));
        } else if row.path().extension().is_some_and(|v| v == "json") {
            out.push(row.path());
        }
    }
    out
}
fn as_equipment(layout: &Layout) -> Equipment {
    Equipment {
        list: layout
            .iter()
            .map(|(hero, parts)| Wearer {
                partner_id: *hero,
                fishing_list: parts
                    .ordinary
                    .iter()
                    .map(|(slot, fish)| Slot {
                        slot_id: *slot,
                        fish_id: *fish,
                    })
                    .collect(),
                fishing_ext_list: parts
                    .extension
                    .iter()
                    .map(|(slot, fish)| Slot {
                        slot_id: *slot,
                        fish_id: *fish,
                    })
                    .collect(),
            })
            .collect(),
    }
}
fn snapshot() -> Snapshot {
    Snapshot {
        identity: Identity(7, "ns_fixture".into()),
        partners: vec![
            Partner {
                partner_id: 10,
                star: 13,
                power: 1000,
            },
            Partner {
                partner_id: 20,
                star: 13,
                power: 100,
            },
            Partner {
                partner_id: 99,
                star: 13,
                power: 200,
            },
        ],
        library: [1, 2, 3, 9, 14, 18, 38]
            .into_iter()
            .map(|fish| LibraryRow {
                fish_id: fish,
                star: 5,
                wear_num: 0,
            })
            .collect(),
        equipment: Equipment {
            list: vec![
                Wearer {
                    partner_id: 10,
                    fishing_list: vec![
                        Slot {
                            slot_id: 1,
                            fish_id: 1,
                        },
                        Slot {
                            slot_id: 2,
                            fish_id: 2,
                        },
                        Slot {
                            slot_id: 3,
                            fish_id: 3,
                        },
                    ],
                    fishing_ext_list: vec![],
                },
                Wearer {
                    partner_id: 99,
                    fishing_list: vec![Slot {
                        slot_id: 1,
                        fish_id: 1,
                    }],
                    fishing_ext_list: vec![],
                },
            ],
        },
    }
}
fn fixture(path: &Path) -> Runner<Fake> {
    let snapshot = snapshot();
    let layout = Rc::new(RefCell::new(snapshot.equipment.layout().unwrap()));
    let store = Store::acquire(path, snapshot.identity.clone()).unwrap();
    Runner {
        port: Fake {
            snapshot,
            layout,
            hooks: Rc::new(Hooks::default()),
            receipt_root: path.into(),
        },
        store,
        rules: Rules::bundled().unwrap(),
    }
}
fn selection() -> Selection {
    Selection::rows(10, [[38, 3], [14, 2], [18, 2], [9, 1]], false).unwrap()
}

#[test]
fn stargod_four_rows_zero_inactive_unique_and_eight_limit() {
    assert_eq!(
        Selection::rows(10, [[38, 2], [14, 0], [18, 3], [9, 1]], false)
            .unwrap()
            .combination,
        vec![[38, 2], [18, 3], [9, 1]]
    );
    assert_eq!(
        Selection::rows(10, [[38, 2], [38, 2], [0, 0], [0, 0]], false),
        Err(Error::Selection)
    );
    assert_eq!(
        Selection::rows(10, [[38, 8], [14, 1], [0, 0], [0, 0]], false),
        Err(Error::Selection)
    );
}
#[test]
fn stargod_canonical_matches_original_python_lexical_keys() {
    let layout = Layout::from([
        (
            2,
            Parts {
                ordinary: BTreeMap::from([(1, 38)]),
                extension: BTreeMap::new(),
            },
        ),
        (
            10,
            Parts {
                ordinary: BTreeMap::from([(2, 14)]),
                extension: BTreeMap::new(),
            },
        ),
    ]);
    assert_eq!(canonical(&layout),"{\"10\": {\"fishing_ext_list\": {}, \"fishing_list\": {\"2\": 14}}, \"2\": {\"fishing_ext_list\": {}, \"fishing_list\": {\"1\": 38}}}");
}
#[test]
fn stargod_four_combination_preparation_and_final_order() {
    let plan = plan(&snapshot(), &selection(), &Rules::bundled().unwrap()).unwrap();
    assert_eq!(
        plan.layout.iter().map(|row| row[1]).collect::<Vec<_>>(),
        vec![38, 38, 38, 14, 14, 18, 18, 9]
    );
    let writes: Vec<_> = plan
        .operations
        .iter()
        .filter(|op| op[0] == 10 && op[2] != 0)
        .collect();
    assert_eq!(
        writes[..3].iter().map(|row| row[2]).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
}
#[test]
fn stargod_capacity_counts_wearers_releases_whole_person_and_returns_single() {
    let rules = Rules::bundled().unwrap();
    let mut s = snapshot();
    s.library.iter_mut().find(|r| r.fish_id == 38).unwrap().star = 1;
    s.equipment.list.push(Wearer {
        partner_id: 20,
        fishing_list: vec![Slot {
            slot_id: 5,
            fish_id: 38,
        }],
        fishing_ext_list: vec![],
    });
    let select = Selection {
        partner: 10,
        combination: vec![[38, 8]],
        release: true,
    };
    let p = plan(&s, &select, &rules).unwrap();
    assert_eq!(p.displaced, vec![[20, 5]]);
    assert_eq!(p.temporary, vec![[20, 5]]);
    assert_eq!(p.operations.last(), Some(&[20, 5, 38]));
    s.equipment
        .list
        .last_mut()
        .unwrap()
        .fishing_list
        .push(Slot {
            slot_id: 6,
            fish_id: 38,
        });
    let p = plan(&s, &select, &rules).unwrap();
    assert_eq!(p.displaced, vec![[20, 5], [20, 6]]);
    assert!(p.temporary.is_empty());
    assert_eq!(
        plan(
            &s,
            &Selection {
                release: false,
                ..select
            },
            &rules
        ),
        Err(Error::Capacity)
    );
}
#[test]
fn stargod_locked_extension_and_link_slots_never_mutate() {
    let rules = Rules::bundled().unwrap();
    let mut s = snapshot();
    s.partners[0].star = 9;
    assert_eq!(plan(&s, &selection(), &rules), Err(Error::Selection));
    s.partners[0].star = 13;
    s.equipment.list[0].fishing_ext_list.push(Slot {
        slot_id: 1,
        fish_id: 38,
    });
    assert_eq!(plan(&s, &selection(), &rules), Err(Error::ProtectedSlots));
    s.equipment.list[0].fishing_ext_list.clear();
    s.equipment.list[0].fishing_list.push(Slot {
        slot_id: 9,
        fish_id: 38,
    });
    assert_eq!(plan(&s, &selection(), &rules), Err(Error::ProtectedSlots));
}
#[test]
fn stargod_json_duplicate_keys_and_foreign_identity_rejected() {
    assert_eq!(
        receipts::parse(
            br#"{"schema":1,"schema":1}"#,
            &Identity(7, "ns_fixture".into())
        )
        .unwrap_err(),
        Error::Receipt
    );
    let s = snapshot();
    let p = plan(&s, &selection(), &Rules::bundled().unwrap()).unwrap();
    let receipt = Receipt::new(&s, &p);
    let raw = serde_json::to_vec(&receipt).unwrap();
    assert_eq!(
        receipts::parse(&raw, &Identity(8, "ns_fixture".into())).unwrap_err(),
        Error::Receipt
    );
}
#[test]
fn stargod_process_owned_receipt_lock_conflicts_without_stale_flag() {
    let temp = tempfile::tempdir().unwrap();
    let identity = Identity(7, "ns_fixture".into());
    let first = Store::acquire(temp.path(), identity.clone()).unwrap();
    assert!(matches!(
        Store::acquire(temp.path(), identity.clone()),
        Err(Error::Busy)
    ));
    drop(first);
    assert!(Store::acquire(temp.path(), identity).is_ok());
}
#[tokio::test]
async fn stargod_actual_runtime_three_combination_cycles_restore_whole_layout() {
    let temp = tempfile::tempdir().unwrap();
    let mut runner = fixture(temp.path());
    let original = runner.port.layout.borrow().clone();
    for _ in 0..3 {
        let p = runner.preview(&selection()).await.unwrap();
        let name = runner.execute(&p).await.unwrap();
        assert_eq!(runner.store.read(&name).unwrap().status, Status::Applied);
        runner.restore(&name).await.unwrap();
        assert_eq!(*runner.port.layout.borrow(), original);
        assert_eq!(runner.store.read(&name).unwrap().status, Status::Restored);
    }
}
#[tokio::test]
async fn stargod_unknown_after_wire_blocks_new_run_without_replay_then_restores() {
    let temp = tempfile::tempdir().unwrap();
    let mut runner = fixture(temp.path());
    let original = runner.port.layout.borrow().clone();
    let p = runner.preview(&selection()).await.unwrap();
    runner.port.hooks.unknown_at.set(1);
    assert_eq!(runner.execute(&p).await.unwrap_err(), Error::Unconfirmed);
    assert_eq!(runner.port.hooks.writes.get(), 1);
    let name = runner.store.all().unwrap()[0].0.clone();
    let layout = runner.port.layout.clone();
    let hooks = runner.port.hooks.clone();
    let snapshot = runner.port.snapshot.clone();
    drop(runner);
    hooks.unknown_at.set(0);
    let store = Store::acquire(temp.path(), snapshot.identity.clone()).unwrap();
    let mut second = Runner {
        port: Fake {
            snapshot,
            layout,
            hooks: hooks.clone(),
            receipt_root: temp.path().into(),
        },
        store,
        rules: Rules::bundled().unwrap(),
    };
    assert_eq!(second.execute(&p).await.unwrap_err(), Error::Pending);
    assert_eq!(hooks.writes.get(), 1);
    second.restore(&name).await.unwrap();
    assert_eq!(*second.port.layout.borrow(), original);
}
#[tokio::test]
async fn stargod_postwrite_external_change_stops_before_next_operation() {
    let temp = tempfile::tempdir().unwrap();
    let mut runner = fixture(temp.path());
    let p = runner.preview(&selection()).await.unwrap();
    runner.port.hooks.tamper_at.set(2);
    assert_eq!(runner.execute(&p).await.unwrap_err(), Error::Mismatch);
    assert_eq!(runner.port.hooks.writes.get(), 2);
    assert_eq!(runner.store.all().unwrap()[0].1.status, Status::Pending);
}
#[tokio::test]
async fn stargod_final_individual_detail_mismatch_never_marks_applied() {
    let temp = tempfile::tempdir().unwrap();
    let mut runner = fixture(temp.path());
    let p = runner.preview(&selection()).await.unwrap();
    runner.port.hooks.detail_wrong.set(true);
    assert_eq!(runner.execute(&p).await.unwrap_err(), Error::Mismatch);
    assert_eq!(runner.store.all().unwrap()[0].1.status, Status::Pending);
}
#[tokio::test]
async fn stargod_manual_drift_refuses_restore_without_new_writes() {
    let temp = tempfile::tempdir().unwrap();
    let mut runner = fixture(temp.path());
    let p = runner.preview(&selection()).await.unwrap();
    let name = runner.execute(&p).await.unwrap();
    let changed = changed(&runner.port.layout.borrow(), [99, 1, 2]).unwrap();
    *runner.port.layout.borrow_mut() = changed;
    let count = runner.port.hooks.writes.get();
    assert_eq!(runner.restore(&name).await.unwrap_err(), Error::ManualDrift);
    assert_eq!(runner.port.hooks.writes.get(), count);
}
#[tokio::test]
async fn stargod_interrupted_restore_keeps_durable_prefix_and_resumes() {
    let temp = tempfile::tempdir().unwrap();
    let mut runner = fixture(temp.path());
    let original = runner.port.layout.borrow().clone();
    let p = runner.preview(&selection()).await.unwrap();
    let name = runner.execute(&p).await.unwrap();
    runner
        .port
        .hooks
        .stop_at
        .set(runner.port.hooks.writes.get() + 1);
    assert_eq!(runner.restore(&name).await.unwrap_err(), Error::Cancelled);
    assert_eq!(runner.store.read(&name).unwrap().status, Status::Restoring);
    runner.port.hooks.stop_at.set(0);
    runner.restore(&name).await.unwrap();
    assert_eq!(*runner.port.layout.borrow(), original);
}
#[test]
fn stargod_original_missing_duplicate_exception_is_narrow() {
    let s = snapshot();
    let select = Selection {
        partner: 10,
        combination: vec![[38, 8]],
        release: false,
    };
    let p = plan(&s, &select, &Rules::bundled().unwrap()).unwrap();
    let mut receipt = Receipt::new(&s, &p);
    let mut current = s.equipment.layout().unwrap();
    for op in p.operations.iter().take(8) {
        current = changed(&current, *op).unwrap();
        receipt.states.push(canonical(&current));
        receipt.attempted += 1;
    }
    receipt.confirmed = receipt.attempted - 1;
    // Latest operation is an added repeated fish; remove only an earlier attempted copy.
    let latest = p.operations[receipt.attempted - 1];
    assert_eq!(latest[2], 38);
    let earlier = p.operations[..receipt.attempted - 1]
        .iter()
        .rev()
        .find(|op| op[2] == 38)
        .unwrap();
    current = changed(&current, [10, earlier[1], 0]).unwrap();
    assert!(runtime::interrupted_duplicate(&receipt, &current).unwrap());
    let other = changed(&current, [99, 1, 2]).unwrap();
    assert!(!runtime::interrupted_duplicate(&receipt, &other).unwrap());
}
#[test]
fn stargod_restore_repeated_wearer_is_added_before_single_wearer() {
    let mut s = snapshot();
    s.equipment.list[0].fishing_list = vec![
        Slot {
            slot_id: 1,
            fish_id: 38,
        },
        Slot {
            slot_id: 2,
            fish_id: 38,
        },
    ];
    s.equipment.list.push(Wearer {
        partner_id: 20,
        fishing_list: vec![Slot {
            slot_id: 3,
            fish_id: 38,
        }],
        fishing_ext_list: vec![],
    });
    let p = plan(&s, &selection(), &Rules::bundled().unwrap()).unwrap();
    let mut receipt = Receipt::new(&s, &p);
    receipt.operations.push([20, 3, 0]);
    let current = Layout::new();
    let before = s.equipment.layout().unwrap();
    let ops = runtime::restore_operations(&receipt, &current, &before).unwrap();
    let fish: Vec<_> = ops
        .iter()
        .filter(|op| op[2] == 38)
        .map(|op| op[0])
        .collect();
    assert_eq!(fish, vec![10, 10, 20]);
}
#[test]
fn stargod_cloud_exact_password_formats_and_fail_closed() {
    for (text, expected) in [
        ("password=\"fixture\"", "fixture"),
        ("密码：fixture", "fixture"),
        ("{\"password\":\"fixture\",\"enabled\":true}", "fixture"),
        ("password = \" with spaces \"", " with spaces "),
    ] {
        assert_eq!(&*super::access::parse_password(text, "").unwrap(), expected);
    }
    for text in [
        "",
        "星神穿戴密码",
        "password=\"\"",
        "password=a\npassword=b",
        "{\"password\":\"fixture\",\"enabled\":false}",
        "{broken}",
    ] {
        assert!(super::access::parse_password(text, "").is_err());
    }
}
#[test]
fn stargod_cloud_cancelled_window_revokes_prior_grant_and_foreign_role() {
    let nonce = crate::assets::SessionNonce::generate();
    let identity = Identity(7, "ns_fixture".into());
    let window = super::access::Window::begin(identity.clone(), nonce).unwrap();
    let grant = window.test_grant();
    assert!(grant.current(&identity, nonce).is_ok());
    assert!(grant
        .current(&Identity(8, "ns_fixture".into()), nonce)
        .is_err());
    window.cancel();
    assert!(grant.current(&identity, nonce).is_err());
}

#[test]
fn stargod_cloud_native_envelope_reads_only_current_text_and_rejects_metadata() {
    use base64::Engine;
    fn field(number: u8, raw: &[u8]) -> Vec<u8> {
        assert!(raw.len() < 128);
        let mut out = vec![(number << 3) | 2, raw.len() as u8];
        out.extend_from_slice(raw);
        out
    }
    let text = field(1, b"password=\"fixture-current\"\r\x0f\x1e");
    let mut node = vec![8, 1];
    node.extend(field(6, &text));
    let mut document = vec![8, 1];
    document.extend(field(2, &node));
    let envelope = field(1, &document);
    let payload = json!({"clientVars":{"title":"Fixture title","collab_client_vars":{"initialAttributedText":{"text":[base64::engine::general_purpose::STANDARD.encode(envelope)]}}}});
    let (body, title) = super::access::document_text(&payload).unwrap();
    assert_eq!(
        &*super::access::parse_password(&body, &title).unwrap(),
        "fixture-current"
    );
    assert!(super::access::document_text(
        &json!({"clientVars":{"title":"password=metadata-is-not-content"}})
    )
    .is_err());
}

async fn read_frame(stream: &mut tokio::net::TcpStream) -> (u16, Vec<u8>) {
    use tokio::io::AsyncReadExt;
    let mut size = [0; 4];
    stream.read_exact(&mut size).await.unwrap();
    let length = u32::from_be_bytes(size) as usize;
    assert!((2..=4 * 1024 * 1024).contains(&length));
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.unwrap();
    (
        u16::from_be_bytes(body[..2].try_into().unwrap()),
        body[2..].to_vec(),
    )
}
#[tokio::test]
async fn stargod_local_tcp_real_session_read_preserves_exact31604_body() {
    use crate::{
        codec::{self, Codec},
        transport::{Effect, RequestSpec, Session, PREAMBLE},
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let codec = Arc::new(Codec::new(crate::PROTOCOL).unwrap());
    let peer_codec = codec.clone();
    let expected = as_equipment(&snapshot().equipment.layout().unwrap());
    let response = json!(expected);
    let wanted = response.clone();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut preamble = vec![0; PREAMBLE.len()];
        stream.read_exact(&mut preamble).await.unwrap();
        assert_eq!(&preamble, PREAMBLE);
        loop {
            let (command, body) = read_frame(&mut stream).await;
            if command == 1197 {
                continue;
            }
            assert_eq!(command, 31604);
            assert!(body.is_empty());
            break;
        }
        let body = codec::encode_fields(&peer_codec.schema.recv["31604"], &response, 0).unwrap();
        stream
            .write_all(&codec::frame(31604, &body).unwrap())
            .await
            .unwrap();
        let mut byte = [0];
        let _ = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut byte)).await;
    });
    let cancel = tokio_util::sync::CancellationToken::new();
    let session = Session::connect(address, codec.clone(), &cancel)
        .await
        .unwrap();
    let packet = session
        .request(
            &codec,
            RequestSpec {
                command: 31604,
                expected: 31604,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(2),
            },
            &json!({}),
            &cancel,
        )
        .await
        .unwrap();
    assert!(packet.tail.is_empty());
    assert_eq!(codec.decode(31604, &packet.body).unwrap().data, wanted);
    session.close().await;
    server.await.unwrap();
}
#[tokio::test]
async fn stargod_local_tcp_generic31607_has_zero_wire_without_original_admission() {
    use crate::{
        codec::Codec,
        transport::{Effect, Outcome, RequestSpec, Session, PREAMBLE},
    };
    use tokio::io::AsyncReadExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut preamble = vec![0; PREAMBLE.len()];
        stream.read_exact(&mut preamble).await.unwrap();
        let mut byte = [0];
        assert_eq!(
            stream.read(&mut byte).await.unwrap(),
            0,
            "no signature or31607 bytes may enter"
        );
    });
    let cancel = tokio_util::sync::CancellationToken::new();
    let codec = Arc::new(Codec::new(crate::PROTOCOL).unwrap());
    let session = Session::connect(address, codec.clone(), &cancel)
        .await
        .unwrap();
    let result = session
        .request(
            &codec,
            RequestSpec {
                command: 31607,
                expected: 31607,
                effect: Effect::Mutation,
                timeout: Duration::from_secs(2),
            },
            &json!({"partner_id":10,"fish_id":38,"slot_id":1}),
            &cancel,
        )
        .await;
    assert_eq!(result.unwrap_err().outcome, Outcome::NotSent);
    session.close().await;
    server.await.unwrap();
}


#[test]
fn stargod_receipt_extreme_attempt_counts_refuse_without_panic_in_every_status() {
    let s = snapshot();
    let p = plan(&s, &selection(), &Rules::bundled().unwrap()).unwrap();
    for status in [Status::Pending, Status::Applied, Status::Restoring, Status::Restored] {
        let mut receipt = Receipt::new(&s, &p);
        receipt.status = status;
        receipt.attempted = usize::MAX;
        receipt.confirmed = usize::MAX;
        let raw = serde_json::to_vec(&receipt).unwrap();
        let result = std::panic::catch_unwind(|| receipts::parse(&raw, &s.identity));
        assert!(matches!(result, Ok(Err(Error::Receipt))), "{status:?}");
    }
}

#[tokio::test]
async fn stargod_applied_receipt_replays_original_states_and_keeps_legacy_extensions() {
    let temp = tempfile::tempdir().unwrap();
    let mut runner = fixture(temp.path());
    let p = runner.preview(&selection()).await.unwrap();
    let name = runner.execute(&p).await.unwrap();
    let mut receipt = runner.store.read(&name).unwrap();
    receipt.extensions.insert("legacy_extra".into(), json!({"preserve": [0, false]}));
    let raw = serde_json::to_vec(&receipt).unwrap();
    let accepted = receipts::parse(&raw, &p.identity).unwrap();
    assert_eq!(accepted.extensions["legacy_extra"], json!({"preserve": [0, false]}));
    receipt.states[1] = canonical(&changed(&receipt.before.layout().unwrap(), [99, 1, 3]).unwrap());
    assert_eq!(receipts::parse(&serde_json::to_vec(&receipt).unwrap(), &p.identity).unwrap_err(), Error::Receipt);
}

#[test]
fn stargod_original_operation_lock_cannot_silently_move_to_an_independent_file() {
    let temp = tempfile::tempdir().unwrap();
    let identity = Identity(7, "ns_fixture".into());
    let first = Store::acquire(temp.path(), identity.clone()).unwrap();
    let folder = std::fs::read_dir(temp.path()).unwrap().next().unwrap().unwrap().path();
    let path = folder.join("operation.lock");
    let retained = folder.join("retained-operation.lock");
    #[cfg(windows)]
    {
        assert!(std::fs::rename(&path, &retained).is_err());
        first.current().unwrap();
        assert!(matches!(Store::acquire(temp.path(), identity.clone()), Err(Error::Busy)));
        drop(first);
        std::fs::rename(&path, &retained).unwrap();
        std::fs::write(&path, [0]).unwrap();
        assert!(Store::acquire(temp.path(), identity).is_ok());
    }
    #[cfg(unix)]
    {
        std::fs::rename(&path, &retained).unwrap();
        std::fs::write(&path, [0]).unwrap();
        let second = Store::acquire(temp.path(), identity).unwrap();
        assert_eq!(first.current(), Err(Error::Storage));
        second.current().unwrap();
    }
}


#[tokio::test]
async fn stargod_pending_restore_origin_cannot_authorize_manual_drift_or_another_write() {
    let temp = tempfile::tempdir().unwrap();
    let mut runner = fixture(temp.path());
    let p = runner.preview(&selection()).await.unwrap();
    runner.port.hooks.unknown_at.set(1);
    assert_eq!(runner.execute(&p).await.unwrap_err(), Error::Unconfirmed);
    let (name, mut receipt) = runner.store.all().unwrap().remove(0);
    let drift = changed(&runner.port.layout.borrow(), [99, 1, 3]).unwrap();
    assert!(!receipt.states.contains(&canonical(&drift)));
    *runner.port.layout.borrow_mut() = drift.clone();
    receipt.restore_origin = Some(canonical(&drift));
    runner.store.save(&name, &receipt).unwrap();
    runner.port.hooks.unknown_at.set(0);
    let writes = runner.port.hooks.writes.get();
    assert_eq!(runner.restore(&name).await.unwrap_err(), Error::ManualDrift);
    assert_eq!(runner.port.hooks.writes.get(), writes);
    assert_eq!(*runner.port.layout.borrow(), drift);
}
