"""Black-market carts cannot spend from stale/unknown state or count previews."""

from copy import deepcopy
import json
import itertools
from pathlib import Path
import socket
import struct
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import blackshop_runtime as B
import nvshen_bot as N
import task_config as TC
import task_feature as T
import task_runner as TR

IDENTITIES = itertools.count(100)


def value(fields):
    return {field["name"]: [] if field["type"] == "array" else ""
            if field["type"] == "string" else 0 for field in fields}


class Game:
    def __init__(self):
        self.codec = N.Codec(json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8")))
        self.sock, self.cli = object(), self
        self.bot = SimpleNamespace(cli=self, role={"rid": next(IDENTITIES), "srv_id": "fixture", "name": "Fixture"})
        self.timestamp = 1793181600
        self.shelf = dict(value(self.codec.recv["13403"]), type=4, code=1, free_count=5, num=1,
                          refresh_time=self.timestamp + 7200, item_list=[self.item(14001, 11)])
        self.balances = {"lev": 100, "activity": 120, "gold": 1000, "red_gold": 100, "coin": 100000,
                         "hero_exp": 0}
        self.bag = {"volume": 100, "open_times": 0, "item_list": [
            dict(value(self.codec.recv["10500"][-1]["fields"]), id=1, base_id=10001, quantity=50)]}
        self.calls, self.overrides = [], {}
        self.update = True
        self.on_send = lambda _: None
        self.on_money = lambda: None
        self.refreshed_items = [self.item(14001, 22)]

    def item(self, bid, order, **changes):
        row = dict(value(self.codec.recv["13403"][-1]["fields"]), item_id=bid,
                   order=order, item_num=1, pay_type=3, price=100, discount=80, limit_count=1)
        row.update(changes)
        return row

    def now(self):
        return self.timestamp

    def assets(self, **kwargs):
        self.on_money()
        return deepcopy(self.balances)

    def send(self, command, values=None, **kwargs):
        values = {} if values is None else values
        self.calls.append((command, deepcopy(values)))
        body = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], body)
        assert decoded == values and used == len(body)
        if command == 13403:
            reply = deepcopy(self.shelf)
        elif command == 10500:
            reply = deepcopy(self.bag)
        elif command == 13407:
            row = next(row for row in self.shelf["item_list"] if row["order"] == values["order"])
            if self.update:
                row["has_buy"] += 1
                cost = row["discount"] or row["price"]
                if row["pay_type"] in (1, 3):
                    self.balances["coin" if row["pay_type"] == 1 else "gold"] -= cost
                else:
                    self.bag["item_list"][0]["quantity"] -= cost
                fields = {bid: name for name, bid in T.ASSET_NAME2ID.items()}
                if row["item_id"] in fields:
                    name = fields[row["item_id"]]
                    self.balances[name] = self.balances.get(name, 0) + row["item_num"]
                else:
                    found = next((item for item in self.bag["item_list"] if item["base_id"] == row["item_id"]), None)
                    if found is None:
                        found = dict(value(self.codec.recv["10500"][-1]["fields"]),
                                     id=len(self.bag["item_list"]) + 1, base_id=row["item_id"], quantity=0)
                        self.bag["item_list"].append(found)
                    found["quantity"] += row["item_num"]
            reply = {"code": 1, "msg": "", "type": 4, "order": values["order"], "num": values["num"]}
        elif command == 13405:
            if self.update:
                if self.shelf["free_count"]:
                    self.shelf["free_count"] -= 1
                else:
                    self.shelf["count"] += 1
                    self.balances["gold"] -= 20
                self.shelf["item_list"] = deepcopy(self.refreshed_items)
            reply = deepcopy(self.shelf)
        else:
            raise AssertionError(command)
        self.on_send(command)
        result = self.overrides.get(command, reply)
        if callable(result):
            result = result(reply)
        if isinstance(result, Exception):
            raise result
        return deepcopy(result)

    def commands(self):
        return [command for command, _ in self.calls]


class BlackshopTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        patcher = patch.object(B, "journal_path", side_effect=lambda role: Path(folder.name) / f"{role['rid']}.json")
        patcher.start()
        self.addCleanup(patcher.stop)

    def run_shop(self, game, options=None, stop=None):
        return B.run_blackshop(game, {"items": "14001:1", "dry_run": False,
                                     "auto_coin": False, "allow_diamonds": True,
                                     "coin_reserve": 0,
                                     **(options or {})}, lambda _: None, stop)

    def test_default_empty_cart_and_explicit_empty_cart_never_query_or_spend(self):
        game = Game()
        self.assertTrue(B.run_blackshop(game, {"auto_coin": False}).skipped)
        self.assertTrue(self.run_shop(game, {"items": ""}).skipped)
        self.assertEqual(game.calls, [])

    def test_cart_supports_existing_single_colon_x_and_fullwidth_comma(self):
        self.assertEqual(B.parse_cart("14001, 10401x2， 10001:3"), [(14001, 1), (10401, 2), (10001, 3)])

    def test_invalid_cart_or_options_fail_before_io_instead_of_silently_dropping_items(self):
        bad = [{"items": text} for text in (
            "14001:0", "14001:-1", "14001:1,", "14001:1,bad", "14001:1,14001:1",
            "0:1", "4294967296:1", "1:101", "1:100,2:1", "1:1:2")]
        bad += [{"items": None}, {"items": []}, {"max_refresh": True},
                {"max_refresh": -1}, {"max_refresh": 31}, {"dry_run": 1}, {"allow_paid": "yes"}]
        for options in bad:
            game = Game()
            result = self.run_shop(game, options)
            self.assertFalse(result.ok, options)
            self.assertEqual(game.calls, [], options)

    def test_preview_never_claims_purchases_or_uses_refresh_even_with_paid_enabled(self):
        game = Game()
        result = self.run_shop(game, {"dry_run": True, "allow_paid": True})
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.skipped)
        self.assertEqual(result.done, 0)
        self.assertEqual(game.commands(), [13403])
        self.assertEqual(len(result.replies[0]["planned"]), 1)
        self.assertEqual(result.replies[0]["purchases"], [])

    def test_real_purchase_requires_native_one_piece_ack_fresh_shelf_and_exact_payment(self):
        game = Game()
        result = self.run_shop(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.commands(), [13403, 13403, 10500, 13403, 13407, 13403, 10500])
        self.assertEqual(game.balances["gold"], 920)
        self.assertTrue(result.replies[0]["paymentVerified"])

    def test_full_price_and_gold_coin_or_item_currency_are_confirmed(self):
        for currency in (1, 3, 10001):
            game = Game()
            game.shelf["item_list"][0].update(pay_type=currency, price=10, discount=0)
            result = self.run_shop(game)
            self.assertTrue(result.ok, (currency, result.detail))
            self.assertEqual(result.done, 1)
            self.assertEqual(result.replies[0]["purchases"][0]["cost"], 10)

    def test_refresh_reselects_new_order_and_confirms_free_counter_and_unchanged_diamonds(self):
        game = Game()
        game.shelf["item_list"] = [game.item(999, 11)]
        result = self.run_shop(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["refreshes"], [{"paid": False, "freeLeft": 4}])
        buys = [values for command, values in game.calls if command == 13407]
        self.assertEqual(buys, [{"type": 4, "order": 22, "buy_type": 1, "num": 1}])
        self.assertEqual(game.balances["gold"], 920)

    def test_free_refresh_zero_or_refresh_limit_zero_never_sends_refresh(self):
        for free, maximum in ((0, 3), (5, 0)):
            game = Game()
            game.shelf.update(free_count=free, item_list=[game.item(999, 11)])
            result = self.run_shop(game, {"max_refresh": maximum})
            self.assertFalse(result.ok)
            self.assertEqual(game.commands(), [13403])
            self.assertEqual(result.done, 0)

    def test_paid_refresh_requires_explicit_option_and_confirms_exact_twenty_diamonds(self):
        game = Game()
        game.shelf.update(free_count=0, item_list=[game.item(999, 11)])
        result = self.run_shop(game, {"allow_paid": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(game.balances["gold"], 900)
        self.assertEqual(result.replies[0]["refreshes"], [{"paid": True, "freeLeft": 0}])

    def test_multiple_units_use_separate_native_slots_not_one_oversized_purchase(self):
        game = Game()
        game.shelf["item_list"].append(game.item(14001, 12))
        game.shelf["num"] = 2
        result = self.run_shop(game, {"items": "14001:2"})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual([values["num"] for command, values in game.calls if command == 13407], [1, 1])

    def test_partial_purchase_kept_when_remainder_not_on_shelf_and_no_free_refresh(self):
        game = Game()
        game.shelf["free_count"] = 0
        result = self.run_shop(game, {"items": "14001:2"})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["pending"][14001], 1)

    def test_second_cart_item_is_reselected_after_refresh_not_bought_from_previous_shelf(self):
        game = Game()
        game.refreshed_items = [game.item(10401, 77)]
        result = self.run_shop(game, {"items": "14001:1,10401:1"})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual([values["order"] for command, values in game.calls if command == 13407], [11, 77])

    def test_missing_malformed_wrong_type_or_duplicate_shelf_stops_without_write(self):
        for change in (
            lambda value: None, lambda value: {}, lambda value: dict(value, type=5),
            lambda value: dict(value, _trailing=0), lambda value: dict(value, code=True),
            lambda value: {key: item for key, item in value.items() if key != "free_count"},
            lambda value: dict(value, free_count=6),
            lambda value: dict(value, item_list=value["item_list"] * 2),
            lambda value: dict(value, item_list=[dict(value["item_list"][0], item_num=0)]),
        ):
            game = Game()
            game.overrides[13403] = change
            result = self.run_shop(game)
            self.assertFalse(result.ok)
            self.assertEqual(game.commands(), [13403])

    def test_unknown_refused_wrong_identity_or_send_error_purchase_never_retried(self):
        for ack in (None, {}, OSError("fixture"), {"code": 0, "msg": "no", "type": 4, "order": 11, "num": 1},
                    {"code": 1, "msg": "", "type": 5, "order": 11, "num": 1},
                    {"code": 1, "msg": "", "type": 4, "order": 12, "num": 1},
                    {"code": 1, "msg": "", "type": 4, "order": 11, "num": 2}):
            game = Game()
            game.overrides[13407] = ack
            result = self.run_shop(game)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(game.commands().count(13407), 1)
            self.assertEqual(game.commands()[-1], 13407)

    def test_ack_without_new_purchase_count_or_payment_does_not_count_as_done(self):
        game = Game()
        game.update = False
        result = self.run_shop(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(game.commands().count(13407), 1)

    def test_unrelated_shelf_change_after_purchase_does_not_confirm(self):
        game = Game()
        game.on_send = lambda command: game.shelf.update(count=10) if command == 13407 else None
        result = self.run_shop(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)

    def test_missing_or_non_decrementing_refresh_reply_never_retried(self):
        for missing in (True, False):
            game = Game()
            game.shelf["item_list"] = [game.item(999, 11)]
            if missing:
                game.overrides[13405] = None
            else:
                game.update = False
            result = self.run_shop(game)
            self.assertFalse(result.ok)
            self.assertEqual(game.commands().count(13405), 1)
            self.assertEqual(game.commands().count(13407), 0)

    def test_stale_prewrite_shelf_or_free_counter_prevents_any_mutation(self):
        for moment in ("query", "money"):
            game = Game()
            if moment == "query":
                game.on_send = lambda command: game.shelf.update(free_count=4) if len(game.calls) == 1 else None
            else:
                game.on_money = lambda: game.shelf.update(free_count=4)
            result = self.run_shop(game)
            self.assertFalse(result.ok)
            self.assertNotIn(13407, game.commands())
            self.assertNotIn(13405, game.commands())

    def test_insufficient_or_invalid_payment_snapshot_prevents_purchase(self):
        for balances in ({"lev": 1, "activity": 0, "coin": 100}, {"lev": 1, "activity": 0, "coin": 100,
                         "gold": 1, "red_gold": 0}, None):
            game = Game()
            game.balances = balances
            result = self.run_shop(game)
            self.assertFalse(result.ok)
            self.assertNotIn(13407, game.commands())

    def test_socket_role_transport_stop_and_day_changes_stop_before_write(self):
        for change in ("socket", "role", "transport", "stop", "day"):
            game = Game()
            stopped = [False]
            def sent(command):
                if change == "socket":
                    game.sock = object()
                elif change == "role":
                    game.bot.role["rid"] += 1
                elif change == "transport":
                    game._transport_err = "fixture"
                elif change == "stop":
                    stopped[0] = True
                else:
                    game.timestamp += 86400
            game.on_send = sent
            result = self.run_shop(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok)
            self.assertEqual(game.commands(), [13403])

    def test_initial_stop_and_expired_counter_prevent_writes(self):
        game = Game()
        self.assertFalse(self.run_shop(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])
        game = Game()
        game.shelf["refresh_time"] = game.timestamp
        self.assertFalse(self.run_shop(game).ok)
        self.assertNotIn(13407, game.commands())

    def test_registered_entry_uses_runtime_and_preserves_saved_input_and_default(self):
        game = Game()
        options = {"items": "14001:1", "dry_run": True}
        before = deepcopy(options)
        with patch.object(T, "make_r", return_value=game):
            task = TR.build_tasks()["blackshop"]
            result = task.run(game.bot, {"params": {"blackshop": options}, "log": lambda _: None})
        self.assertTrue(result.skipped)
        self.assertEqual(options, before)
        self.assertFalse(task.default)
        self.assertFalse(TC.defaults("blackshop")["dry_run"])

    def test_release_and_frozen_origin_inventories_include_new_shared_runtime(self):
        import build_exe
        import build_release
        self.assertIn("blackshop_runtime", build_exe.HIDDEN)
        self.assertIn("blackshop_runtime.py", build_release.RUNTIME)

    def test_every_split_package_contains_registered_blackshop_runtime(self):
        import build_release
        plan = build_release._split_plan(verbose=False)
        self.assertEqual(len(plan), 7)
        self.assertTrue(all("blackshop_runtime.py" in item["files"] for item in plan))

    def test_fresh_payment_missing_stock_update_and_stock_update_without_payment_both_fail(self):
        for corrupt in ("money", "stock"):
            game = Game()
            def sent(command):
                if command == 13407:
                    if corrupt == "money":
                        game.balances["gold"] += 80
                    else:
                        game.shelf["item_list"][0]["has_buy"] = 0
            game.on_send = sent
            result = self.run_shop(game)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(game.commands().count(13407), 1)

    def test_free_refresh_cannot_silently_deduct_diamonds(self):
        game = Game()
        game.shelf["item_list"] = [game.item(999, 11)]
        game.on_send = lambda command: game.balances.update(gold=game.balances["gold"] - 20) if command == 13405 else None
        result = self.run_shop(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.replies[0]["refreshes"], [])
        self.assertNotIn(13407, game.commands())

    def test_native_black_market_limit_is_one_even_when_protocol_limit_is_zero(self):
        game = Game()
        game.shelf["item_list"][0].update(limit_count=0, has_buy=1)
        result = self.run_shop(game, {"max_refresh": 0})
        self.assertFalse(result.ok)
        self.assertNotIn(13407, game.commands())

    def test_counter_expiring_during_payment_query_stops_before_purchase(self):
        game = Game()
        game.on_money = lambda: setattr(game, "timestamp", game.shelf["refresh_time"])
        result = self.run_shop(game)
        self.assertFalse(result.ok)
        self.assertNotIn(13407, game.commands())

    def test_successful_first_purchase_retained_when_second_reply_missing(self):
        game = Game()
        game.shelf["item_list"].append(game.item(10401, 12))
        game.shelf["num"] = 2
        game.overrides[13407] = lambda reply: reply if reply["order"] == 11 else None
        result = self.run_shop(game, {"items": "14001:1,10401:1"})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.commands().count(13407), 2)

    def test_three_singleton_replies_wait_for_target_and_keep_unrelated_push(self):
        for command in (13403, 13405, 13407):
            game = Game()
            left, right = socket.socketpair()
            client = N.GameClient(game.codec, "fixture", 0)
            client.sock = left
            self.addCleanup(client.close)
            self.addCleanup(right.close)
            expected = game.shelf if command != 13407 else {
                "code": 1, "msg": "", "type": 4, "order": 11, "num": 1}
            body = game.codec.enc_fields(game.codec.recv[str(command)], expected)
            notice = game.codec.enc_fields(game.codec.recv["20300"], {"activity_box": []})
            right.sendall(struct.pack(">IH", len(notice) + 2, 20300) + notice
                          + struct.pack(">IH", len(body) + 2, command) + body)
            with patch.object(client, "send"):
                actual = T._ask(client, command, {}, secs=0.2)
            self.assertEqual(actual, expected)
            self.assertIn(20300, [cmd for cmd, _ in client.frames])

    def test_default_coin_policy_buys_every_coin_offer_and_only_free_refreshes(self):
        game = Game()
        game.balances["coin"] = 2000000
        game.shelf["item_list"] = [game.item(10001, 1, pay_type=1), game.item(22, 2, pay_type=1),
                                    game.item(14001, 3, pay_type=3)]
        game.refreshed_items = [game.item(22, 4, pay_type=1), game.item(14001, 5, pay_type=3)]
        result = B.run_blackshop(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 7)
        self.assertEqual(len(result.replies[0]["refreshes"]), 5)
        self.assertTrue(all(row["pay_type"] == 1 for row in result.replies[0]["purchases"]))
        self.assertEqual(game.balances["gold"], 1000)
        self.assertEqual(game.shelf["free_count"], 0)

    def test_explicit_diamond_cart_does_not_authorize_diamond_purchase(self):
        game = Game()
        result = self.run_shop(game, {"allow_diamonds": False, "max_refresh": 0})
        self.assertFalse(result.ok)
        self.assertNotIn(13407, game.commands())
        self.assertEqual(game.balances["gold"], 1000)

    def test_paid_refresh_permission_does_not_grant_purchase_permission(self):
        game = Game()
        game.shelf["free_count"] = 0
        result = self.run_shop(game, {"allow_diamonds": False, "allow_paid": True, "max_refresh": 1})
        self.assertFalse(result.ok)
        self.assertEqual(game.commands().count(13405), 1)
        self.assertNotIn(13407, game.commands())
        self.assertEqual(game.balances["gold"], 980)

    def test_disabled_auto_refresh_never_refreshes_even_if_paid_authorized(self):
        game = Game()
        game.shelf["item_list"] = []
        self.run_shop(game, {"auto_refresh": False, "allow_paid": True})
        self.assertNotIn(13405, game.commands())

    def test_coin_budget_and_reserve_stop_without_overspending(self):
        for options in ({"coin_budget": 79}, {"coin_reserve": 99950}):
            game = Game()
            game.shelf["item_list"][0]["pay_type"] = 1
            result = self.run_shop(game, options)
            self.assertFalse(result.ok)
            self.assertNotIn(13407, game.commands())

    def test_combined_diamond_budget_caps_paid_refresh_and_purchase(self):
        game = Game()
        game.shelf.update(free_count=0, item_list=[])
        result = self.run_shop(game, {"allow_paid": True, "diamond_budget": 99})
        self.assertFalse(result.ok)
        self.assertEqual(game.commands().count(13405), 1)
        self.assertNotIn(13407, game.commands())

    def test_unknown_coin_write_is_fenced_across_a_new_run(self):
        game = Game()
        game.balances["coin"] = 2000000
        game.shelf["item_list"][0]["pay_type"] = 1
        game.overrides[13407] = None
        result = self.run_shop(game)
        self.assertFalse(result.ok)
        game.overrides.clear()
        result = self.run_shop(game)
        self.assertFalse(result.ok)
        self.assertIn("未确认的操作记录", result.detail)
        self.assertEqual(game.commands().count(13407), 1)

    def test_invalid_new_flags_and_budgets_fail_before_query(self):
        for options in ({"auto_coin": 1}, {"auto_refresh": "yes"}, {"allow_diamonds": 1},
                        {"diamond_budget": True}, {"coin_budget": -1}, {"coin_reserve": -1}):
            game = Game()
            self.assertFalse(self.run_shop(game, options).ok)
            self.assertEqual(game.calls, [])

    def test_coin_label_with_secondary_currency_is_not_auto_purchased(self):
        game = Game()
        game.balances["coin"] = 2000000
        game.shelf["item_list"][0].update(pay_type=1, pay_type2=3, price2=10)
        result = B.run_blackshop(game, {"max_refresh": 0})
        self.assertTrue(result.ok)
        self.assertNotIn(13407, game.commands())
        self.assertEqual(game.balances["gold"], 1000)

    def test_payment_without_item_delivery_does_not_count_and_fences_retry(self):
        game = Game()
        def remove_delivery(command):
            if command == 13407:
                game.bag["item_list"] = [item for item in game.bag["item_list"] if item["base_id"] != 14001]
        game.on_send = remove_delivery
        result = self.run_shop(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertIn("道具到账", result.detail)
        self.assertFalse(self.run_shop(game).ok)
        self.assertEqual(game.commands().count(13407), 1)

    def test_expensive_coin_offer_does_not_hide_later_affordable_offer(self):
        game = Game()
        game.balances["coin"] = 2000000
        game.shelf["item_list"] = [game.item(10001, 1, pay_type=1, discount=200),
                                    game.item(22, 2, pay_type=1, discount=50)]
        result = B.run_blackshop(game, {"coin_budget": 100, "coin_reserve": 0})
        self.assertEqual(result.done, 1, result.detail)
        self.assertEqual(result.replies[0]["coinSpent"], 50)
        self.assertEqual([values["order"] for command, values in game.calls if command == 13407], [2])
        self.assertNotIn(13405, game.commands())

    def test_expensive_diamond_offer_does_not_hide_later_affordable_offer(self):
        game = Game()
        game.shelf["item_list"] = [game.item(14001, 1, discount=200), game.item(10401, 2, discount=50)]
        result = self.run_shop(game, {"items": "14001:1,10401:1", "diamond_budget": 100})
        self.assertEqual(result.done, 1, result.detail)
        self.assertEqual(result.replies[0]["diamondSpent"], 50)
        self.assertEqual([values["order"] for command, values in game.calls if command == 13407], [2])
        self.assertNotIn(13405, game.commands())

    def test_confirmed_journal_preserves_before_ack_and_previous_operations(self):
        game = Game()
        game.shelf["item_list"].append(game.item(10401, 12))
        game.shelf["num"] = 2
        result = self.run_shop(game, {"items": "14001:1,10401:1"})
        self.assertTrue(result.ok, result.detail)
        path = B.journal_path(game.bot.role)
        current = json.loads(path.read_text(encoding="utf-8"))
        self.assertIn("before", current)
        self.assertEqual(current["reply"]["order"], 12)
        history = [json.loads(item.read_text(encoding="utf-8")) for item in
                   (path.parent / "history" / path.stem).glob("*.json")]
        self.assertEqual({row["reply"]["order"] for row in history}, {11, 12})

    def test_ack_is_saved_even_if_independent_delivery_verification_fails(self):
        game = Game()
        game.update = False
        result = self.run_shop(game)
        self.assertFalse(result.ok)
        record = json.loads(B.journal_path(game.bot.role).read_text(encoding="utf-8"))
        self.assertEqual(record["state"], "pending")
        self.assertEqual(record["reply"]["code"], 1)

    def test_skipped_order_does_not_mask_external_shelf_change(self):
        game = Game()
        game.shelf["item_list"] = [game.item(14001, 1, discount=200), game.item(10401, 2, discount=50)]
        calls = [0]
        def change():
            calls[0] += 1
            if calls[0] == 2:
                game.shelf["item_list"][1]["item_id"] = 10001
        game.on_money = change
        result = self.run_shop(game, {"items": "14001:1,10401:1", "diamond_budget": 100})
        self.assertFalse(result.ok)
        self.assertNotIn(13407, game.commands())

    def test_history_from_previous_success_is_retained_when_next_write_is_unknown(self):
        game = Game()
        game.shelf["item_list"].append(game.item(10401, 12))
        game.shelf["num"] = 2
        game.overrides[13407] = lambda reply: reply if reply["order"] == 11 else None
        result = self.run_shop(game, {"items": "14001:1,10401:1"})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        path = B.journal_path(game.bot.role)
        pending = json.loads(path.read_text(encoding="utf-8"))
        self.assertEqual(pending["state"], "pending")
        self.assertEqual(pending["target"]["order"], 12)
        history = [json.loads(item.read_text(encoding="utf-8")) for item in
                   (path.parent / "history" / path.stem).glob("*.json")]
        self.assertEqual(len(history), 1)
        self.assertEqual(history[0]["reply"]["order"], 11)

    def test_lock_failure_cannot_send_purchase_or_refresh(self):
        game = Game()
        with B.Journal(game.bot.role):
            result = self.run_shop(game)
        self.assertFalse(result.ok)
        self.assertNotIn(13407, game.commands())
        self.assertNotIn(13405, game.commands())

    def test_coin_drop_during_item_read_cannot_spend_below_reserve(self):
        game = Game()
        game.shelf["item_list"][0]["pay_type"] = 1
        game.balances["coin"] = 120
        queries = [0]
        def drop():
            queries[0] += 1
            if queries[0] == 2:
                game.balances["coin"] = 95
        game.on_money = drop
        result = self.run_shop(game, {"coin_reserve": 30})
        self.assertFalse(result.ok)
        self.assertNotIn(13407, game.commands())
        self.assertEqual(game.balances["coin"], 95)
        self.assertFalse(B.journal_path(game.bot.role).exists())

    def test_diamond_drop_during_item_read_stops_before_purchase(self):
        game = Game()
        queries = [0]
        def drop():
            queries[0] += 1
            if queries[0] == 2:
                game.balances["gold"] -= 50
        game.on_money = drop
        result = self.run_shop(game)
        self.assertFalse(result.ok)
        self.assertNotIn(13407, game.commands())
        self.assertEqual(game.balances["gold"], 950)
        self.assertFalse(B.journal_path(game.bot.role).exists())

    def test_coin_drop_during_bag_reply_is_detected_before_purchase(self):
        game = Game()
        game.shelf["item_list"][0]["pay_type"] = 1
        game.balances["coin"] = 120
        game.on_send = lambda command: game.balances.update(coin=95) if command == 10500 else None
        result = self.run_shop(game, {"coin_reserve": 30})
        self.assertFalse(result.ok)
        self.assertNotIn(13407, game.commands())
        self.assertEqual(game.balances["coin"], 95)
        self.assertFalse(B.journal_path(game.bot.role).exists())

    def test_red_diamond_drop_during_reads_cannot_be_masked_by_coin_purchase(self):
        game = Game()
        game.shelf["item_list"][0]["pay_type"] = 1
        game.on_send = lambda command: game.balances.update(red_gold=90) if command == 10500 else None
        result = self.run_shop(game)
        self.assertFalse(result.ok)
        self.assertNotIn(13407, game.commands())
        self.assertEqual(game.balances["coin"], 100000)
        self.assertFalse(B.journal_path(game.bot.role).exists())


class MainBlackshopTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_gui_defaults_coin_and_free_refresh_on_diamond_permissions_off(self):
        from config_dialog import TaskConfigDialog
        dialog = TaskConfigDialog(self.window, "blackshop", {})
        self.assertTrue(dialog._cur("auto_coin"))
        self.assertTrue(dialog._cur("auto_refresh"))
        self.assertEqual(dialog._cur("max_refresh"), 5)
        self.assertFalse(dialog._cur("allow_diamonds"))
        self.assertFalse(dialog._cur("allow_paid"))
        self.assertFalse(dialog._cur("dry_run"))
        self.assertFalse(dialog.widgets["diamond_budget"][1].isEnabled())
        dialog._set("allow_diamonds", True)
        self.assertTrue(dialog.widgets["diamond_budget"][1].isEnabled())
        dialog._set("allow_diamonds", False)
        dialog._set("auto_refresh", False)
        self.assertFalse(dialog.widgets["max_refresh"][1].isEnabled())
        self.assertFalse(dialog.widgets["allow_paid"][1].isEnabled())
        dialog.reject()
        self.assertFalse(dialog.run_requested)
        dialog.deleteLater()

    def test_save_and_execute_uses_regular_gui_worker_after_modal_releases_owner(self):
        from config_dialog import TaskConfigDialog
        from PyQt5 import QtCore
        self.connect_fixture()
        captured = []
        original = TaskConfigDialog.exec_
        def execute(dialog):
            QtCore.QTimer.singleShot(0, dialog.run_button.click)
            return original(dialog)
        def start(keys, **values):
            captured.append((keys, deepcopy(values["params"]), self.window._operation_active()))
            return True
        with patch.object(TaskConfigDialog, "exec_", execute), patch.object(TC, "save_params", return_value=True), \
                patch.object(self.window, "_confirm_spend", return_value=True), \
                patch.object(self.window, "_start_worker", side_effect=start):
            self.window.on_task_config_single("blackshop")
        self.assertEqual(len(captured), 1)
        self.assertEqual(captured[0][0], ["blackshop"])
        self.assertFalse(captured[0][2])
        self.assertFalse(captured[0][1]["blackshop"]["allow_diamonds"])
        self.assertFalse(captured[0][1]["blackshop"]["allow_paid"])

    def test_actual_gui_worker_preview_finishes_without_counting_purchases_or_changing_settings(self):
        game = Game()
        game.bot, self.bot.cli = self.bot, game
        self.connect_fixture()
        before = deepcopy(self.window.params)
        selected = self.window.checked_keys()
        results = []
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        params = deepcopy(before)
        params["blackshop"] = {"items": "14001:1", "dry_run": True}
        with patch.object(T, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["blackshop"], action="run", params=params))
            self.spin(lambda: bool(results))
        result = results[0]["blackshop"]
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.skipped)
        self.assertEqual(result.done, 0)
        self.assertEqual(self.window.params, before)
        self.assertEqual(self.window.checked_keys(), selected)
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())
        self.assertEqual(game.commands(), [13403])

    def test_actual_gui_stop_during_read_keeps_unknown_result_failed_and_never_spends(self):
        game = Game()
        game.bot, self.bot.cli = self.bot, game
        self.connect_fixture()
        entered, release = self.event(), self.event()
        def sent(command):
            entered.set()
            release.wait(4)
        game.on_send = sent
        results = []
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        params = deepcopy(self.window.params)
        params["blackshop"] = {"items": "14001:1", "dry_run": False}
        with patch.object(T, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["blackshop"], action="run", params=params))
            self.spin(entered.is_set)
            self.window.on_stop()
            self.assertFalse(self.window.btn_start.isEnabled())
            release.set()
            self.spin(lambda: bool(results))
        self.assertFalse(results[0]["blackshop"].ok)
        self.assertEqual(game.commands(), [13403])
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())


if __name__ == "__main__":
    unittest.main()
