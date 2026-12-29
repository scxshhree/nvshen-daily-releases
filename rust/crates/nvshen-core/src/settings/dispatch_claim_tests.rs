use super::*;

#[test]
fn explicit_false_zero_dry_and_hidden_only_routes_preserve_original_meaning() {
    assert!(
        !options(Entry::GuildBoxPart, &json!({"claim_voyage":false}))
            .unwrap()
            .enabled
    );
    assert!(
        options(Entry::GuildBoxPart, &json!({"dry_run":true}))
            .unwrap()
            .dry
    );
    assert!(
        !options(Entry::DispatchFirstPart, &json!({"max_orders":0}))
            .unwrap()
            .enabled
    );
    assert!(
        !options(Entry::DispatchFirstPart, &json!({"claim_first":false}))
            .unwrap()
            .enabled
    );
    assert!(
        options(
            Entry::DispatchOnly,
            &json!({"claim_only":true,"max_orders":0})
        )
        .unwrap()
        .enabled
    );
    assert!(options(Entry::DispatchOnly, &json!({})).is_err());
}
#[test]
fn malformed_original_flags_and_mixed_unsupported_modes_refuse() {
    for key in [
        "dry_run",
        "only_diamond",
        "claim_first",
        "claim_only",
        "auto_speedup",
        "unlimited",
    ] {
        for value in [Value::Null, json!(0), json!("false")] {
            assert!(options(Entry::DispatchOnly, &json!({"claim_only":true,(key):value})).is_err());
        }
    }
    for value in [
        json!({"claim_voyage":true,"add_buff":true}),
        json!({"buy_count":true}),
        json!({"claim_war":0}),
    ] {
        assert!(options(Entry::GuildBoxPart, &value).is_err());
    }
    for value in [
        json!({"claim_only":true,"max_orders":101}),
        json!({"claim_only":true,"max_orders":true}),
        json!({"claim_only":true,"maintenance":true}),
        json!({"claim_only":true,"block_ids":[0]}),
        json!({"claim_only":true,"pick_mode":"unknown"}),
    ] {
        assert!(options(Entry::DispatchOnly, &value).is_err());
    }
}
#[cfg(windows)]
#[test]
fn protected_source_revision_hidden_row_and_archive_are_bound_together() {
    let folder = tempfile::tempdir().unwrap();
    let admission = fixture_admission(
        folder.path(),
        json!({"claim_only":true}),
        Entry::DispatchOnly,
    )
    .unwrap();
    admission.recheck().unwrap();
    let protected = fs::read(&admission.store.path).unwrap();
    fs::write(
        admission.source.join("task_params.json"),
        b"{\"dispatch\":{\"claim_only\":true}}\n",
    )
    .unwrap();
    assert!(admission.recheck().is_err());
    assert_eq!(fs::read(&admission.store.path).unwrap(), protected);
}
#[cfg(windows)]
#[test]
fn protected_only_default_or_alias_projection_cannot_replace_original_row() {
    for row in [
        json!({"claim_only":true}),
        json!({"claim_first":false,"max_orders":0}),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let admission = fixture_admission(
            folder.path(),
            row.clone(),
            if row.get("claim_only").is_some() {
                Entry::DispatchOnly
            } else {
                Entry::DispatchFirstPart
            },
        )
        .unwrap();
        let saved = admission
            .store
            .update(Some(&admission.revision), |document| {
                document.params.get_mut("dispatch").unwrap()["claim_only"] = json!(false);
                Ok(())
            })
            .unwrap();
        assert!(admission
            .store
            .dispatch_claim_admission(saved.revision.as_deref(), admission.entry)
            .is_err());
        assert!(admission.recheck().is_err());
    }
}
