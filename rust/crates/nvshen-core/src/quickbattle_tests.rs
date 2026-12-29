use super::*;

fn state(free: u8, paid: u8) -> State {
    State {
        fast_combat_num: paid,
        fast_combat_max: 3,
        auto_num: 0,
        auto_num_max: 3,
        is_auto_combat: 0,
        fast_combat_add_time: 0,
        fast_combat_w_num: 0,
        fast_combat_p_num: 0,
        fast_combat_free_num: free,
        is_holiday: 0,
    }
}
fn vouchers(values: &[(u32, u32)]) -> Vouchers {
    Vouchers(values.iter().copied().collect())
}

#[test]
fn original_defaults_and_hidden_preview_are_preserved() {
    assert_eq!(
        Options::parse(None).unwrap(),
        Options {
            times: 5,
            stop_on_empty: true,
            buy_50: true,
            dry: false,
        }
    );
    let options = Options::parse(Some(&json!({
        "times":0,"stop_on_empty":false,"buy_50":false,"dry_run":true,"original_extra":7
    })))
    .unwrap();
    assert_eq!(options.times, 0);
    assert!(!options.stop_on_empty);
    assert!(!options.buy_50);
    assert!(options.dry);
    assert!(!options.writes());
    assert_eq!(
        options.next(&state(9, 0), &vouchers(&[]), 0).unwrap(),
        Next::Limit
    );
}

#[test]
fn bools_strings_negative_fractional_and_excessive_limits_are_not_reinterpreted() {
    for times in [
        json!(true),
        json!("2"),
        json!(-1),
        json!(1.2),
        json!(12),
        Value::Null,
    ] {
        assert!(Options::parse(Some(&json!({"times":times}))).is_err());
    }
    for key in ["stop_on_empty", "buy_50", "dry_run"] {
        for bad in [json!(0), json!(1), json!("false"), Value::Null] {
            let mut value = json!({});
            value[key] = bad;
            assert!(Options::parse(Some(&value)).is_err());
        }
    }
    assert!(Options::parse(Some(&json!([]))).is_err());
}

#[test]
fn priority_and_paid_limit_exception_match_original_runtime() {
    let mut options = Options::parse(Some(&json!({"times":2}))).unwrap();
    assert_eq!(
        options.next(&state(1, 0), &vouchers(&[(7, 2)]), 0).unwrap(),
        Next::Use(Mode::Free)
    );
    assert_eq!(
        options.next(&state(0, 0), &vouchers(&[(7, 2)]), 0).unwrap(),
        Next::Use(Mode::Voucher)
    );
    assert_eq!(
        options.next(&state(0, 0), &vouchers(&[]), 2).unwrap(),
        Next::Use(Mode::Paid50)
    );
    assert_eq!(
        options.next(&state(1, 0), &vouchers(&[]), 2).unwrap(),
        Next::Limit
    );
    assert_eq!(
        options.next(&state(0, 0), &vouchers(&[(7, 1)]), 2).unwrap(),
        Next::Limit
    );
    assert_eq!(
        options.next(&state(0, 1), &vouchers(&[]), 1).unwrap(),
        Next::Exhausted
    );
    options.buy_50 = false;
    assert_eq!(
        options.next(&state(0, 0), &vouchers(&[]), 0).unwrap(),
        Next::Exhausted
    );
}

#[test]
fn privilege_and_holiday_use_counters_never_become_free_stock() {
    let mut current = state(0, 1);
    current.fast_combat_p_num = 6;
    current.fast_combat_w_num = 3;
    current.is_holiday = 1;
    let options = Options::parse(None).unwrap();
    assert_eq!(
        options.next(&current, &vouchers(&[]), 0).unwrap(),
        Next::Exhausted
    );
}

#[test]
fn independent_transitions_preserve_every_unrelated_counter() {
    let before = state(2, 0);
    let mut after = before.clone();
    after.fast_combat_free_num = 1;
    assert!(before
        .transition(&vouchers(&[]), &after, &vouchers(&[]), Mode::Free)
        .is_ok());
    after.fast_combat_p_num = 1;
    assert!(before
        .transition(&vouchers(&[]), &after, &vouchers(&[]), Mode::Free)
        .is_err());
    assert!(state(0, 0)
        .transition(
            &vouchers(&[(7, 2), (8, 1)]),
            &state(0, 0),
            &vouchers(&[(7, 1), (8, 1)]),
            Mode::Voucher
        )
        .is_ok());
    assert!(state(0, 0)
        .transition(
            &vouchers(&[(7, 1)]),
            &state(0, 0),
            &vouchers(&[]),
            Mode::Voucher
        )
        .is_ok());
    assert!(state(0, 0)
        .transition(
            &vouchers(&[(7, 2), (8, 1)]),
            &state(0, 0),
            &vouchers(&[(7, 2), (9, 0)]),
            Mode::Voucher
        )
        .is_err());
    assert!(state(0, 0)
        .transition(&vouchers(&[]), &state(0, 1), &vouchers(&[]), Mode::Paid50)
        .is_ok());
    assert!(state(0, 1)
        .transition(&vouchers(&[]), &state(0, 2), &vouchers(&[]), Mode::Paid50)
        .is_err());
}

#[test]
fn fifty_diamond_path_never_authorizes_red_gold_or_a_higher_price() {
    let original = Wallet {
        gold: 200,
        red_gold: 0,
    };
    assert!(original
        .confirms(
            &Wallet {
                gold: 150,
                red_gold: 0
            },
            Mode::Paid50
        )
        .is_ok());
    for next in [
        Wallet {
            gold: 100,
            red_gold: 0,
        },
        Wallet {
            gold: 0,
            red_gold: 0,
        },
        Wallet {
            gold: 151,
            red_gold: 0,
        },
        Wallet {
            gold: 150,
            red_gold: 1,
        },
    ] {
        assert!(original.confirms(&next, Mode::Paid50).is_err());
    }
    assert!(Wallet {
        gold: 500,
        red_gold: 1
    }
    .permits(Mode::Paid50)
    .is_err());
    assert!(Wallet {
        gold: 49,
        red_gold: 0
    }
    .permits(Mode::Paid50)
    .is_err());
    assert!(original
        .confirms(
            &Wallet {
                gold: 199,
                red_gold: 0
            },
            Mode::Free
        )
        .is_err());
    assert!(original
        .confirms(
            &Wallet {
                gold: 210,
                red_gold: 0
            },
            Mode::Voucher
        )
        .is_ok());
}

#[test]
fn native_state_requires_complete_exact_shape_and_valid_flags() {
    let value = serde_json::to_value(state(0, 0)).unwrap();
    assert!(State::parse(value.clone()).is_ok());
    for key in value.as_object().unwrap().keys() {
        let mut missing = value.clone();
        missing.as_object_mut().unwrap().remove(key);
        assert!(State::parse(missing).is_err());
    }
    let mut changed = value;
    changed["new_server_field"] = json!(1);
    assert!(State::parse(changed).is_err());
    let mut current = state(0, 0);
    current.is_holiday = 2;
    assert!(current.validate().is_err());
    current = state(0, 0);
    current.fast_combat_num = 4;
    assert!(current.validate().is_err());
}
