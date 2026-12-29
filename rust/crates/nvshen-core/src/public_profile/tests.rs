use super::*;
#[test]
fn nickname_nfkc_full_casefold_prefix_and_python13_character_classes_are_preserved() {
    assert!(match_name("straSSe", "ＳＴＲＡẞＥ", false).unwrap());
    assert!(match_name("café", "[Ｓ１２] ★ＣＡＦＥ\u{0301}★", true).unwrap());
    assert!(match_name("demo_user", "[s472] 言言-一七", true).unwrap());
    assert!(!match_name("a", "[s1] A", false).unwrap());
    assert!(!unicode::printable("x\u{0000}"));
    assert!(match_name("σ", "Σ", false).unwrap());
    assert!(match_name("ffi", "ﬃ", false).unwrap());
}
#[test]
fn attributes_require_every_native_uint32_and_preserve_tenths_of_a_percent() {
    let mut value = json!({});
    for key in ATTRS {
        value[*key] = json!(4294967295u32);
    }
    let rows = attributes(&value).unwrap();
    let crit = rows.iter().find(|a| a.key == "crit_rate").unwrap();
    assert_eq!(crit.raw, u32::MAX);
    assert_eq!(crit.text, "429496729.5%");
    value.as_object_mut().unwrap().remove("def");
    assert!(attributes(&value).is_err());
    value["def"] = json!(false);
    assert!(attributes(&value).is_err());
}
#[test]
fn target_is_a_rid_server_pair_and_large_power_stays_exact_decimal() {
    assert!(Target {
        rid: 7,
        server: "ns_301".into()
    }
    .validate()
    .is_ok());
    assert!(Target {
        rid: 0,
        server: "ns_301".into()
    }
    .validate()
    .is_err());
    assert!(Target {
        rid: 7,
        server: "../ns_301".into()
    }
    .validate()
    .is_err());
    assert_eq!(
        decimal(&json!("90071992547409931234567890")).unwrap(),
        "90071992547409931234567890"
    );
    assert!(decimal(&json!("9.001e20")).is_err());
}
#[test]
fn displayed_partner_collision_cannot_authorize_another_species() {
    let mut raw = json!({"partner_list":[{"id":1,"bid":1001,"lev":80,"star":5,"quality":3,"awaken_lev":1}],"room_partner_list":[{"id":1,"bid":1002,"lev":80,"star":5,"quality":3,"awaken_lev":1}]});
    assert!(partners(&raw).is_err());
    raw["room_partner_list"][0]["bid"] = json!(1001);
    let rows = partners(&raw).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].display_sources.len(), 2);
}
#[test]
fn native_rank_contract_is_local_and_does_not_replace_existing_pvp_codec() {
    let old = crate::codec::Codec::bundled().unwrap();
    let old_schema = serde_json::to_value(&old.schema.recv["12900"]).unwrap();
    let native = native::codec().unwrap();
    let expected:Vec<crate::codec::Field>=serde_json::from_value(rules()["protocols"]["recv"]["12900"].clone()).unwrap();
    assert_eq!(native.schema.recv["12900"],expected);
    assert!(native.schema.recv.contains_key("31500"));
    assert_eq!(
        old_schema,
        serde_json::to_value(&crate::codec::Codec::bundled().unwrap().schema.recv["12900"])
            .unwrap()
    );
}
#[test]
fn profile_query_rejects_arbitrary_command_and_partner_body() {
    assert!(serde_json::from_value::<Query>(json!({"current":{"generation":7,"rid":7,"serverId":"ns_300"},"target":{"rid":9,"server":"ns_301"},"command":10315})).is_err());
    assert!(serde_json::from_value::<PartnerQuery>(json!({"query":{"current":{"generation":7,"rid":7,"serverId":"ns_300"},"target":{"rid":9,"server":"ns_301"}},"partnerId":7,"body":{}})).is_err());
}
