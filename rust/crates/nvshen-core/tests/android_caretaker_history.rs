#![cfg(target_os = "android")]

use nvshen_core::{
    accounts::Binding,
    credentials::{
        android::{install_provider, Provider, NONCE_BYTES},
        Error,
    },
    free_rewards::Kind,
    history::{ManualDailyHistoryStep, Outcome, Query, Record, Store, Verification},
    login::service::ManualDailyPhase,
    migration,
};
use ring::{
    aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM},
    rand::{SecureRandom, SystemRandom},
};
use std::sync::{Arc, RwLock};
use zeroize::Zeroizing;

// This standalone test process has no Android Activity. Its ephemeral key
// exercises authenticated history storage, not the application's Keystore.
struct FixtureProvider(RwLock<LessSafeKey>);

fn new_key() -> LessSafeKey {
    let mut key = Zeroizing::new([0; 32]);
    SystemRandom::new().fill(&mut *key).unwrap();
    LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &*key).unwrap())
}

impl Provider for FixtureProvider {
    fn encrypt(&self, raw: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
        let mut nonce = [0; NONCE_BYTES];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| Error::Protection)?;
        let mut ciphertext = Zeroizing::new(raw.to_vec());
        self.0
            .read()
            .map_err(|_| Error::Protection)?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad),
                &mut *ciphertext,
            )
            .map_err(|_| Error::Protection)?;
        let mut sealed = Zeroizing::new(vec![1]);
        sealed.extend_from_slice(&nonce);
        sealed.extend_from_slice(&ciphertext);
        Ok(sealed)
    }

    fn decrypt(&self, sealed: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
        let nonce = sealed
            .get(1..1 + NONCE_BYTES)
            .and_then(|nonce| nonce.try_into().ok())
            .ok_or(Error::Invalid)?;
        let ciphertext = sealed.get(1 + NONCE_BYTES..).ok_or(Error::Invalid)?;
        let mut opened = Zeroizing::new(ciphertext.to_vec());
        let length = self
            .0
            .read()
            .map_err(|_| Error::Protection)?
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad),
                &mut opened,
            )
            .map_err(|_| Error::Protection)?
            .len();
        opened.truncate(length);
        Ok(opened)
    }
}

#[test]
fn persisted_caretaker_history_reopens_confirmed_prefix_and_unknown_write_on_android() {
    let provider = Arc::new(FixtureProvider(RwLock::new(new_key())));
    install_provider(provider.clone()).unwrap();

    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("source");
    std::fs::create_dir(&source).unwrap();
    let path = source.join("run-history-v1.sqlite3");
    let mut row = Record::failed_attempt(
        &Binding {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Caretaker fixture".into(),
        },
        vec![],
        String::new(),
    );
    row.stop_reason = None;
    row.results.push(Outcome {
        task: "dispatch".into(),
        kind: Kind::Pending,
        done: 1,
        remaining_rewards: 0,
        detail: "second result unknown; do not resend".into(),
        observations: vec![],
    });
    row.verification.push(Verification {
        task: "dispatch".into(),
        write_result_unknown: true,
        mirror_finalization_pending: false,
    });
    row.caretaker_maintenance = true;
    row.steps = vec![
        ManualDailyHistoryStep {
            task: "dispatch".into(),
            phase: ManualDailyPhase::Completed,
            detail: "first assignment confirmed".into(),
        },
        ManualDailyHistoryStep {
            task: "dispatch".into(),
            phase: ManualDailyPhase::Pending,
            detail: "second assignment unconfirmed".into(),
        },
    ];
    Store::new(&path).append(&row).unwrap();
    let before = std::fs::read(&path).unwrap();
    assert!(!before
        .windows(b"first assignment confirmed".len())
        .any(|bytes| bytes == b"first assignment confirmed"));

    let reopened = Store::new(&path);
    let list = reopened
        .list(&Query {
            limit: 10,
            issues_only: true,
            ..Query::default()
        })
        .unwrap();
    assert_eq!(list.total, 1);
    assert_eq!(list.rows[0].id, row.id);
    let saved = reopened.get(&row.id).unwrap().unwrap();
    assert!(saved.caretaker_maintenance);
    assert_eq!(saved.role.rid, row.role.rid);
    assert_eq!(saved.role.server_id, row.role.server_id);
    assert_eq!(saved.results[0].done, 1);
    assert_eq!(saved.results[0].kind, Kind::Pending);
    assert!(saved.verification[0].write_result_unknown);
    assert_eq!(saved.steps.len(), 2);
    assert_eq!(saved.steps[0].phase, ManualDailyPhase::Completed);
    assert_eq!(saved.steps[1].phase, ManualDailyPhase::Pending);
    assert_eq!(std::fs::read(&path).unwrap(), before);

    let password = "history-transfer-fixture-strong";
    let mut package = Vec::new();
    migration::export(&source, password, |bytes| {
        package.extend_from_slice(bytes);
        Ok(())
    })
    .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);
    *provider.0.write().unwrap() = new_key();
    assert!(reopened.get(&row.id).is_err());
    let destination = directory.path().join("destination");
    migration::import(&destination, &package, password).unwrap();
    let active = migration::generation::folder(&destination).unwrap();
    let restored = Store::new(&active.join("run-history-v1.sqlite3"));
    let restored = restored.get(&row.id).unwrap().unwrap();
    assert_eq!(
        serde_json::to_value(&restored).unwrap(),
        serde_json::to_value(&row).unwrap()
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
}
