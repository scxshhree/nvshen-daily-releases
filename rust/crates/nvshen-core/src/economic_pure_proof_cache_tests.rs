use super::*;
use std::cell::Cell;
#[test]
fn pure_proof_exact_bytes_reuse_and_family_isolation() {
    let cache = Cache::new(1024, 8);
    let calls = Cell::new(0);
    let verify = || {
        calls.set(calls.get() + 1);
        Ok::<_, ()>(())
    };
    let raw = r#"{"state":"complete","credits":20,"debits":5}"#;
    cache.validate(Family::TrialTraining, raw, verify).unwrap();
    cache.validate(Family::TrialTraining, raw, verify).unwrap();
    assert_eq!(calls.get(), 1);
    cache.validate(Family::ShopPurchase, raw, verify).unwrap();
    cache.validate(Family::Interstellar, raw, verify).unwrap();
    assert_eq!(calls.get(), 3);
}
#[test]
fn pure_proof_changed_refund_and_corrupt_bytes_revalidate_without_negative_cache() {
    let cache = Cache::new(1024, 8);
    let calls = Cell::new(0);
    let verify = |raw: &str| {
        cache.validate(Family::ShopPurchase, raw, || {
            calls.set(calls.get() + 1);
            let value: serde_json::Value = serde_json::from_str(raw).map_err(|_| ())?;
            if value["grossDebit"] != 5 || value["grossCredit"] != 20 || value["refund"] != 0 {
                return Err(());
            }
            Ok(())
        })
    };
    let valid = r#"{"grossDebit":5,"grossCredit":20,"refund":0}"#;
    verify(valid).unwrap();
    verify(valid).unwrap();
    assert_eq!(calls.get(), 1);
    for changed in [
        r#"{"grossDebit":6,"grossCredit":20,"refund":1}"#,
        r#"{"grossDebit":5,"grossCredit":21,"refund":0}"#,
        "{broken",
    ] {
        assert!(verify(changed).is_err());
        assert!(verify(changed).is_err());
    }
    assert_eq!(calls.get(), 7);
    assert_eq!(cache.entries.lock().unwrap().items.len(), 1);
}
#[test]
fn pure_proof_canonical_byte_change_and_both_bounds_force_revalidation() {
    let cache = Cache::new(8, 2);
    let calls = Cell::new(0);
    let verify = |raw: &str| {
        cache.validate(Family::TrialTraining, raw, || {
            calls.set(calls.get() + 1);
            Ok::<_, ()>(())
        })
    };
    verify("aa").unwrap();
    verify("bb").unwrap();
    verify("aa").unwrap();
    assert_eq!(calls.get(), 2);
    verify("cc").unwrap();
    verify("aa").unwrap();
    assert_eq!(calls.get(), 4);
    assert_eq!(cache.entries.lock().unwrap().items.len(), 2);
    verify("1234567").unwrap();
    assert_eq!(cache.entries.lock().unwrap().bytes, 7);
    verify("oversized").unwrap();
    verify("oversized").unwrap();
    assert_eq!(calls.get(), 7);
    assert_eq!(cache.entries.lock().unwrap().bytes, 7);
    verify(" a").unwrap();
    verify("a ").unwrap();
    assert_eq!(calls.get(), 9);
    assert!(cache.entries.lock().unwrap().bytes <= 8);
}
#[test]
fn pure_proof_poisoned_cache_never_accepts_without_running_validator() {
    let cache = Cache::new(8, 2);
    let _ = std::panic::catch_unwind(|| {
        let _held = cache.entries.lock().unwrap();
        panic!("test poison")
    });
    let calls = Cell::new(0);
    for _ in 0..2 {
        assert_eq!(
            cache.validate(Family::Interstellar, "ok", || {
                calls.set(calls.get() + 1);
                Err::<(), _>("reject")
            }),
            Err("reject")
        );
    }
    assert_eq!(calls.get(), 2);
}
