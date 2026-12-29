use super::*;
fn common() -> State {
    State::parse(Mode::Arena,&json!({"type":1,"formation_type":1,"hallows_id":0,"pos_info":[{"pos":1,"id":7},{"pos":2,"id":8}]})).unwrap()
}
#[test]
fn wrong_mode_missing_fields_and_partial_arrays_are_rejected() {
    let mut v = json!({"type":1,"formation_type":1,"hallows_id":0,"pos_info":[{"pos":1,"id":7}]});
    assert!(State::parse(Mode::Guildboss, &v).is_err());
    v.as_object_mut().unwrap().remove("hallows_id");
    assert!(State::parse(Mode::Arena, &v).is_err());
    assert!(State::parse(
        Mode::Arena,
        &json!({"type":1,"formation_type":1,"hallows_id":0,"pos_info":[{"pos":1}]})
    )
    .is_err());
}
#[test]
fn duplicate_units_slots_species_and_cross_team_identity_are_rejected() {
    let base = common();
    let mut target = base.teams.clone();
    target[0].positions[1].id = 7;
    assert!(base.target(&target).is_err());
    target[0].positions[1].id = 8;
    target[0].positions[1].pos = 1;
    assert!(base.target(&target).is_err());
    let mut target = base.clone();
    target.teams[0].positions[1].id = 9;
    let heroes = [
        Hero {
            id: 7,
            flag: 0,
            bid: 1001,
            level: 80,
            star: 5,
            power: 100,
            name: "A".into(),
        },
        Hero {
            id: 9,
            flag: 0,
            bid: 1001,
            level: 80,
            star: 5,
            power: 90,
            name: "B".into(),
        },
    ];
    assert!(validate_owned(&base, &target, &heroes, &[], 80).is_err());
    let h=State::parse(Mode::Heavenboss,&json!({"type":2,"formations":[{"order":1,"formation_type":1,"hallows_id":0,"pos_info":[{"pos":1,"id":7}]},{"order":2,"formation_type":1,"hallows_id":0,"pos_info":[{"pos":1,"id":8}]}]})).unwrap();
    let mut teams = h.teams.clone();
    teams[1].positions[0].id = 7;
    assert!(h.target(&teams).is_err());
}
#[test]
fn planes_own_and_borrowed_same_instance_numbers_remain_distinct() {
    let state=State::parse(Mode::Planes,&json!({"formation_type":1,"hallows_id":0,"pos_info":[{"pos":1,"id":7,"flag":0},{"pos":2,"id":7,"flag":1}]})).unwrap();
    assert_eq!(state.teams[0].positions.len(), 2);
    let mut target = state.teams.clone();
    target[0].positions[1].flag = Some(0);
    assert!(state.target(&target).is_err());
}
#[test]
fn labyrinth_read_does_not_offer_a_save_command_that_starts_adventure() {
    let state = State::parse(
        Mode::Labyrinth,
        &json!({"id":0,"combat_num":0,"partners":[]}),
    )
    .unwrap();
    assert!(!Mode::Labyrinth.editable());
    assert!(Mode::Labyrinth.command().is_err());
    assert!(state.target(&[]).is_err());
}
#[test]
fn body_is_derived_from_the_typed_mode_and_slots() {
    let state = common();
    assert_eq!(
        state.body().unwrap(),
        json!({"type":1,"formation_type":1,"hallows_id":0,"pos_info":[{"pos":1,"id":7},{"pos":2,"id":8}]})
    );
    assert!(serde_json::from_value::<Apply>(json!({"input":{"generation":7,"rid":7,"serverId":"ns_300","revision":null,"mode":"arena"},"base":state,"target":[],"command":11212})).is_err());
}
#[cfg(windows)]
#[test]
fn unknown_receipt_blocks_same_rid_alias_and_next_day_but_other_rid_remains_independent() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("free-rewards-v1.sqlite3");
    let base = common();
    let mut teams = base.teams.clone();
    teams[0].positions[0].id = 9;
    let target = base.target(&teams).unwrap();
    let p = receipts::Pending::reserve(
        &path,
        7,
        "ns_300",
        "first-account",
        "gjx",
        &base,
        &target,
        1_795_000_000,
    )
    .unwrap();
    let id = p.id.clone();
    drop(p);
    assert!(receipts::Pending::reserve(
        &path,
        7,
        "ns_300",
        "same-rid-alias",
        "h365",
        &base,
        &target,
        1_795_000_000 + 86400
    )
    .is_err());
    let rows = receipts::read(&path, 7, "ns_300").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, id);
    assert_eq!(rows[0].state, "attempted");
    assert!(receipts::Pending::reserve(
        &path,
        9,
        "ns_300",
        "other-role",
        "gjx",
        &base,
        &target,
        1_795_000_000 + 86400
    )
    .is_ok());
}

#[cfg(windows)]
#[test]
fn an_external_change_to_the_reserved_sql_identity_cannot_be_confirmed() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("free-rewards-v1.sqlite3");
    let base = common();
    let mut teams = base.teams.clone();
    teams[0].positions[0].id = 9;
    let target = base.target(&teams).unwrap();
    let mut pending = receipts::Pending::reserve(
        &path,
        7,
        "ns_300",
        "original-account",
        "gjx",
        &base,
        &target,
        1_795_000_000,
    )
    .unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "UPDATE formation_receipts_v1 SET account='foreign-account' WHERE id=?",
        [&pending.id],
    )
    .unwrap();
    assert!(pending.current().is_err());
    assert!(pending.finish("confirmed").is_err());
    let state: String = db
        .query_row(
            "SELECT state FROM formation_receipts_v1 WHERE id=?",
            [&pending.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(state, "attempted");
}

#[cfg(windows)]
#[test]
fn authenticated_transfer_retains_unknown_formation_row_and_alias_zero_replay() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    std::fs::create_dir(&source).unwrap();
    let path = source.join("free-rewards-v1.sqlite3");
    let base = common();
    let mut teams = base.teams.clone();
    teams[0].positions[0].id = 9;
    let target = base.target(&teams).unwrap();
    let pending = receipts::Pending::reserve(
        &path,
        7,
        "ns_300",
        "formation-original",
        "gjx",
        &base,
        &target,
        1_795_000_000,
    )
    .unwrap();
    let id = pending.id.clone();
    drop(pending);
    let original = std::fs::read(&path).unwrap();
    let mut package = Vec::new();
    let password = "formation-transfer-password";
    crate::migration::export(&source, password, |sealed| {
        package = sealed.to_vec();
        Ok(())
    })
    .unwrap();
    let destination = root.path().join("destination");
    crate::migration::import(&destination, &package, password).unwrap();
    let active = crate::migration::generation::folder(&destination).unwrap();
    let imported = active.join("free-rewards-v1.sqlite3");
    assert_eq!(std::fs::read(&imported).unwrap(), original);
    let rows = receipts::read(&imported, 7, "ns_300").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, id);
    assert_eq!(rows[0].state, "attempted");
    assert!(receipts::Pending::reserve(
        &imported,
        7,
        "ns_300",
        "migrated-alias",
        "h365",
        &base,
        &target,
        1_795_000_000 + 86400
    )
    .is_err());
    assert_eq!(std::fs::read(&imported).unwrap(), original);
    assert_eq!(std::fs::read(&path).unwrap(), original);
}
