use super::*;
use crate::login::Channel;

#[test]
fn actual_account_lease_witness_keeps_the_original_account_and_channel() {
    let root = tempfile::tempdir().unwrap();
    let lease = Lease::account(root.path(),"account",Channel::Gjx).unwrap();
    let witness = lease.dispatch_account_witness("account",Channel::Gjx).unwrap();
    witness.recheck().unwrap();
    assert!(lease.dispatch_account_witness("alias",Channel::Gjx).is_err());
    assert!(lease.dispatch_account_witness("account",Channel::H365).is_err());
}

#[test]
fn actual_role_lease_witness_keeps_both_native_identity_fields() {
    let root = tempfile::tempdir().unwrap();
    let lease = Lease::role(root.path(),7,"ns_300").unwrap();
    lease.dispatch_role_witness(7,"ns_300").unwrap().recheck().unwrap();
    assert!(lease.dispatch_role_witness(8,"ns_300").is_err());
    assert!(lease.dispatch_role_witness(7,"ns_301").is_err());
}

#[test]
fn account_and_role_lease_witness_kinds_cannot_be_exchanged() {
    let root = tempfile::tempdir().unwrap();
    let account = Lease::account(root.path(),"account",Channel::Gjx).unwrap();
    let role = Lease::role(root.path(),7,"ns_300").unwrap();
    assert!(account.dispatch_role_witness(7,"ns_300").is_err());
    assert!(role.dispatch_account_witness("account",Channel::Gjx).is_err());
}

#[test]
fn released_os_lease_cannot_be_kept_alive_by_a_read_witness_clone() {
    let root = tempfile::tempdir().unwrap();
    let lease = Lease::role(root.path(),7,"ns_300").unwrap();
    let first = lease.dispatch_role_witness(7,"ns_300").unwrap();
    let cloned = first.clone();
    drop(lease);
    assert!(first.recheck().is_err());
    assert!(cloned.recheck().is_err());
    assert!(Lease::role(root.path(),7,"ns_300").is_ok());
}

#[test]
fn reacquiring_identical_os_lease_does_not_heal_an_old_read_witness() {
    let root = tempfile::tempdir().unwrap();
    let lease = Lease::account(root.path(),"account",Channel::Gjx).unwrap();
    let old = lease.dispatch_account_witness("account",Channel::Gjx).unwrap();
    drop(lease);
    let replacement = Lease::account(root.path(),"account",Channel::Gjx).unwrap();
    assert!(old.recheck().is_err());
    replacement.dispatch_account_witness("account",Channel::Gjx).unwrap().recheck().unwrap();
}

#[test]
fn a_held_read_witness_does_not_release_the_original_process_lock() {
    let root = tempfile::tempdir().unwrap();
    let lease = Lease::role(root.path(),7,"ns_300").unwrap();
    let witness = lease.dispatch_role_witness(7,"ns_300").unwrap();
    assert!(Lease::role(root.path(),7,"ns_300").is_err());
    witness.recheck().unwrap();
    drop(witness);
    assert!(Lease::role(root.path(),7,"ns_300").is_err());
    drop(lease);
    assert!(Lease::role(root.path(),7,"ns_300").is_ok());
}

#[test]
fn retained_actor_owner_keeps_the_exact_os_lock_but_does_not_heal_a_released_lease() {
    let root = tempfile::tempdir().unwrap();
    for account in [false,true] {
        let acquire = || if account {
            Lease::account(root.path(),"retained",Channel::Gjx)
        } else {Lease::role(root.path(),99,"ns_300")};
        let lease = acquire().unwrap();
        let witness = if account {
            lease.dispatch_account_witness("retained",Channel::Gjx)
        } else {lease.dispatch_role_witness(99,"ns_300")}.unwrap();
        let hold = witness.retain().unwrap();
        drop(lease);
        assert!(witness.recheck().is_err());
        assert!(witness.retain().is_err());
        assert!(acquire().is_err());
        drop(hold);
        assert!(acquire().is_ok());
    }
}
