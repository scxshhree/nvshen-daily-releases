use super::*;

#[test]
fn original_guildwar_defaults_keep_claim_enabled_and_hidden_dry_false() {
    let options = Options::parse(Route::GuildWar, None).unwrap();
    assert!(options.enabled);
    assert!(!options.dry);
}
#[test]
fn active_unimplemented_mixed_modes_refuse_instead_of_being_silently_ignored() {
    for (route, row) in [
        (Route::GuildBox, json!({})),
        (Route::GuildWar, json!({"fight":true})),
        (
            Route::GuildBox,
            json!({"claim_voyage":false,"add_buff":true}),
        ),
        (
            Route::GuildBox,
            json!({"claim_voyage":false,"buy_count":true}),
        ),
    ] {
        assert!(Options::parse(route, Some(&row)).is_err());
    }
}
#[test]
fn explicit_box_only_false_and_hidden_dry_values_are_preserved() {
    let options = Options::parse(
        Route::GuildBox,
        Some(&json!({"claim_voyage":false,
        "claim_war":false,"dry_run":false})),
    )
    .unwrap();
    assert!(!options.enabled && !options.dry);
    let options = Options::parse(Route::GuildBox, Some(&json!({"dry_run":true}))).unwrap();
    assert!(options.enabled && options.dry);
}
#[test]
fn invalid_original_rows_boolean_and_numeric_fields_never_default() {
    for row in [
        json!(null),
        json!([]),
        json!(false),
        json!({"fight":1}),
        json!({"difficulty":0}),
        json!({"max_fight":true}),
        json!({"wait_seconds":601}),
    ] {
        assert!(Options::parse(Route::GuildWar, Some(&row)).is_err());
    }
    assert!(Options::parse(
        Route::GuildBox,
        Some(&json!({"claim_voyage":true,"buy_count":1,"dry_run":true}))
    )
    .is_err());
}
#[test]
fn zero_fight_budget_does_not_authorize_an_enabled_fight_mode() {
    assert!(Options::parse(Route::GuildWar, Some(&json!({"fight":true,"max_fight":0}))).is_err());
    assert!(Options::parse(Route::GuildWar, Some(&json!({"fight":false,"max_fight":0}))).is_ok());
}
#[cfg(windows)]
#[test]
fn protected_hidden_original_source_revision_rechecks_without_projection() {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let path = source.path().join("task_params.json");
    fs::write(
        &path,
        serde_json::to_vec(&json!({"guildwar":{"dry_run":true,"claim_box":false,
        "opaque":{"future":1}}}))
        .unwrap(),
    )
    .unwrap();
    let store = Store::new(destination.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    let original = Original::capture(
        &store,
        saved.revision.as_deref(),
        Some(&source.path().canonicalize().unwrap()),
        Route::GuildWar,
    )
    .unwrap();
    assert!(original.options().dry && !original.options().enabled);
    original.recheck().unwrap();
    let mut raw = fs::read(&path).unwrap();
    raw.push(b' ');
    fs::write(&path, raw).unwrap();
    assert!(original.recheck().is_err());
}
