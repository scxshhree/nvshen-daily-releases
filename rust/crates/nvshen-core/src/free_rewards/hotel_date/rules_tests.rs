use super::*;
#[test]
fn original_default_103_uses_reward_nodes_13_21_27_40_and_runtime_auto_partner() {
    let plan = Plan::parse(None).unwrap();
    assert!(!plan.dry && !plan.skip);
    assert_eq!(plan.requested, 0);
    assert_eq!(plan.tiers.len(), 1);
    assert_eq!(plan.tiers[0].times, 5);
    assert_eq!(plan.tiers[0].nodes, [13, 21, 27, 40]);
    assert_eq!(plan.tiers[0].diamonds, 200);
    assert!(!plan.tiers[0].path.contains(&31));
}
#[test]
fn all_four_native_plots_use_complete_branches_and_exact_terminal_rewards() {
    let rules = Rules::bundled().unwrap();
    for (plot, terminal, diamonds) in [
        (101, 40, 100),
        (102, 44, 100),
        (103, 40, 200),
        (104, 28, 200),
    ] {
        let plan = Plan::parse(Some(&json!({"plot":plot,"times":1}))).unwrap();
        let tier = &plan.tiers[0];
        assert_eq!(tier.path.last(), Some(&terminal));
        assert_eq!(tier.diamonds, diamonds);
        assert_eq!(
            rules.node(plot, terminal).unwrap().reward,
            [[200100500, 1], [3, 100]]
        );
    }
}
#[test]
fn hidden_original_tier_order_ids_paths_and_diamonds_remain_unchanged() {
    let low = vec![
        1, 2, 3, 4, 5, 22, 23, 24, 25, 26, 27, 28, 29, 33, 34, 35, 36, 37, 38, 39, 40,
    ];
    let row = json!({"partner":10512,"tiers":[{"plot":103,"times":2,"id":{"opaque":1},"dia":100,"path":low},
        {"plot":104,"times":1,"id":"second","dia":200}]});
    let plan = Plan::parse(Some(&row)).unwrap();
    assert_eq!(plan.requested, 10512);
    assert_eq!(plan.tiers[0].id, json!({"opaque":1}));
    assert_eq!(plan.tiers[0].path, low);
    assert_eq!(plan.tiers[0].diamonds, 100);
    assert_eq!(plan.tiers[1].id, json!("second"));
    assert_eq!(plan.tiers[1].plot, 104);
}
#[test]
fn zero_empty_disabled_and_hidden_flags_never_restore_default_work() {
    for row in [
        json!({"times":0}),
        json!({"tiers":[]}),
        json!({"tiers":[{"plot":103,"times":5,"enabled":false}]}),
    ] {
        assert!(Plan::parse(Some(&row)).unwrap().tiers.is_empty());
    }
    let plan = Plan::parse(Some(&json!({"skip":true,"dry_run":true,"times":10}))).unwrap();
    assert!(plan.skip && plan.dry);
    assert_eq!(plan.tiers[0].times, 10);
}
#[test]
fn malformed_flags_counts_paths_edges_and_declared_income_refuse_before_io() {
    for row in [
        json!(null),
        json!([]),
        json!({"times":true}),
        json!({"times":11}),
        json!({"partner":true}),
        json!({"partner":42}),
        json!({"plot":999}),
        json!({"skip":"false"}),
        json!({"dry_run":1}),
        json!({"tiers":"bad"}),
        json!({"tiers":[{"plot":103,"times":1,"path":[1,40]}]}),
        json!({"tiers":[{"plot":103,"times":1,"path":[1,1]}]}),
        json!({"tiers":[{"plot":103,"times":1,"dia":999}]}),
        json!({"tiers":[{"plot":103,"times":1,"enabled":1}]}),
    ] {
        assert!(Plan::parse(Some(&row)).is_err(), "{row}");
    }
    let rows = vec![json!({"plot":103,"times":0}); 21];
    assert!(Plan::parse(Some(&json!({"tiers":rows}))).is_err());
}
#[test]
fn native_graph_extensions_missing_edges_rewards_and_source_changes_refuse() {
    for fault in ["schema", "source", "edge", "duplicate", "reward", "missing"] {
        let mut value: Value = serde_json::from_str(include_str!("date_rules.json")).unwrap();
        match fault {
            "schema" => value["schema"] = json!(2),
            "source" => {
                value["sourceHashes"]["src_lua/config/partner_love_data.lua"] = json!("wrong")
            }
            "edge" => value["plots"]["103"]["29"]["next"] = json!([1]),
            "duplicate" => value["plots"]["103"]["29"]["next"] = json!([33, 33]),
            "reward" => value["plots"]["103"]["40"]["reward"] = json!([[3, 0]]),
            _ => {
                value["plots"].as_object_mut().unwrap().remove("104");
            }
        }
        let rules: Rules = serde_json::from_value(value).unwrap();
        assert!(rules.validate().is_err());
    }
}
#[test]
fn every_original_gui_tier_path_is_kept_without_numeric_path_synthesis() {
    let cases = [
        (
            103,
            200,
            vec![
                1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
                24, 25, 26, 27, 28, 29, 33, 34, 35, 36, 37, 38, 39, 40,
            ],
        ),
        (
            104,
            200,
            vec![1, 2, 3, 8, 9, 10, 11, 12, 13, 23, 24, 25, 26, 27, 28],
        ),
        (
            103,
            100,
            vec![
                1, 2, 3, 4, 5, 22, 23, 24, 25, 26, 27, 28, 29, 33, 34, 35, 36, 37, 38, 39, 40,
            ],
        ),
        (
            104,
            100,
            vec![1, 2, 3, 8, 9, 10, 11, 12, 13, 25, 26, 27, 28],
        ),
        (
            101,
            100,
            vec![1, 7, 8, 9, 10, 11, 12, 35, 36, 37, 38, 39, 40],
        ),
        (
            102,
            100,
            vec![
                1, 2, 3, 4, 5, 6, 7, 8, 29, 30, 31, 32, 33, 34, 35, 36, 39, 40, 41, 42, 43, 44,
            ],
        ),
    ];
    for (plot, dia, path) in cases {
        let plan = Plan::parse(Some(
            &json!({"tiers":[{"plot":plot,"times":1,"dia":dia,"path":path}]}),
        ))
        .unwrap();
        assert_eq!(plan.tiers[0].path, path);
        assert_eq!(plan.tiers[0].diamonds, dia);
    }
}
