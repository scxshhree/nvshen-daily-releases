"""Typed shelf/event exchanges, shared-budget reservation and Qt worker guards."""

from collections import Counter
from copy import deepcopy
from pathlib import Path
import unittest
from unittest.mock import patch

import exchange_runtime as E
import task_feature as TF
from test_blackshop_runtime import value
from test_guildsecret_runtime import Game as BaseGame


class Game(BaseGame):
    def __init__(self):
        super().__init__()
        self.page = dict(value(self.codec.recv["13403"]), code=1, type=2, num=2, item_list=[
            dict(value(self.codec.recv["13403"][-1]["fields"]),
                 order=order, item_id=27900 + order, item_num=5, price=100,
                 pay_type=11, limit_count=2) for order in (1, 2)])
        self.events = {"holiday_exchanges": [dict(value(self.codec.recv["16660"][0]["fields"]),
            bid=993066, end_time=self.timestamp + 3600, need_id=500201,
            exchange_list=[dict(value(self.codec.recv["16660"][0]["fields"][-1]["fields"]),
                                aim=1, limit_buy=3, expend_id=500202, expend_num=50,
                                item_list=[{"bid": 27901, "num": 10}, {"bid": 27902, "num": 1}])])]}
        self.bag = Counter({500201: 999, 500202: 100})
        self.balances["hero_soul"] = 150
        self.push_assets = self.credit = self.debit = True

    def send(self, command, values=None, **options):
        values = dict(values or {})
        self.calls.append((command, deepcopy(values)))
        fields = self.codec.send[str(command)]
        encoded = self.codec.enc_fields(fields, values)
        decoded, used = self.codec.dec_fields(fields, encoded)
        assert decoded == values and used == len(encoded)
        if command == 13403:
            reply = deepcopy(self.page)
            reply["type"] = values["type"]
        elif command == 16660:
            reply = deepcopy(self.events)
        elif command in (13407, 16661):
            count = values["num"]
            if command == 13407:
                row = next(row for row in self.page["item_list"] if row["order"] == values["order"])
                cur, cost, awards = row["pay_type"], (row["discount"] or row["price"]) * count, [[row["item_id"], row["item_num"]]]
                if self.update:
                    row["has_buy"] += count
                reply = {"code": 1, "msg": "", "order": values["order"], "num": count, "type": values["type"]}
            else:
                row = self.events["holiday_exchanges"][0]["exchange_list"][0]
                cur, cost = row["expend_id"], row["expend_num"] * count
                awards = [[item["bid"], item["num"]] for item in row["item_list"]]
                if self.update:
                    row["buy_count"] += count
                reply = {"code": 1, "msg": "", "bid": values["bid"], "aim": values["aim"], "buy_count": row["buy_count"]}
            fields = {bid: name for name, bid in TF.ASSET_NAME2ID.items()}
            if self.debit:
                if cur in fields:
                    self.balances[fields[cur]] -= cost
                else:
                    self.bag[cur] -= cost
            if self.credit:
                for bid, amount in awards:
                    if bid in fields:
                        self.balances[fields[bid]] = self.balances.get(fields[bid], 0) + amount * count
                    else:
                        self.bag[bid] += amount * count
            if self.push_assets:
                self.frames.append((10302, dict(value(self.codec.recv["10302"]), **self.balances)))
        elif command == 10500:
            reply = dict(value(self.codec.recv["10500"]), item_list=[
                dict(value(self.codec.recv["10500"][-1]["fields"]),
                     id=index + 1, base_id=bid, quantity=count)
                for index, (bid, count) in enumerate(self.bag.items())])
        else:
            raise AssertionError("No refresh, fallback, purchases or team actions")
        self.on_send(command)
        answer = self.overrides.get(command, reply)
        answer = answer(reply) if callable(answer) else answer
        if isinstance(answer, Exception):
            raise answer
        self.frames.append((command, deepcopy(answer)))
        return deepcopy(answer)


class ExchangeTests(unittest.TestCase):
    def test_saved_product_identity_mismatch_does_not_buy(self):
        game = Game()
        result = self.run_task(game, {"expected_items": {"2:1": 10006}})
        self.assertFalse(result.ok)
        self.assertNotIn(13407, game.codes())

    def test_weekly_limit_without_lifetime_limit_is_purchasable(self):
        game = Game()
        row = game.page["item_list"][0]
        row.update(limit_count=0, limit_week=2)
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.page["item_list"][0]["has_buy"], 1)

    def run_task(self, game, options=None, stop=None):
        params = {"dry_run": False, "items": "2:1", **(options or {})}
        with patch.object(TF, "make_r", return_value=game):
            return TF.mk_exchange().run(game.bot, {"params": {"exchange": params},
                                                 "log": lambda _: None, "stop": stop})

    def test_native_shelf_purchase_requires_quota_payment_and_inventory(self):
        game = Game()
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.balances["hero_soul"], 50)
        self.assertEqual(game.bag[27901], 5)
        self.assertEqual(game.page["item_list"][0]["has_buy"], 1)
        self.assertFalse(set(game.codes()) & {13405, 13402, 16661})

    def test_event_uses_actual_expend_id_not_header_need_id_and_all_awards(self):
        game = Game()
        result = self.run_task(game, {"items": "evt:993066:1*2"})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["units"], 2)
        self.assertEqual(game.bag[500201], 999)
        self.assertEqual(game.bag[500202], 0)
        self.assertEqual(game.bag[27901], 20)
        self.assertEqual(game.bag[27902], 2)
        self.assertNotIn(13403, game.codes())

    def test_shared_currency_is_reserved_across_items_with_keep_floor(self):
        game = Game()
        result = self.run_task(game, {"items": "2:1,2:2", "keep": "11:25"})
        self.assertFalse(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.codes().count(13407), 1)
        self.assertEqual(result.replies[0]["pending"][0]["missing"], 1)
        self.assertEqual(game.balances["hero_soul"], 50)

    def test_shared_material_is_reserved_between_shelf_and_event(self):
        game = Game()
        game.page["item_list"][0].update(pay_type=500202, price=60)
        result = self.run_task(game, {"items": "2:1,evt:993066:1"})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.bag[500202], 40)
        self.assertNotIn(16661, game.codes())

    def test_explicit_list_cannot_bypass_diamond_consent_or_budget(self):
        for options in ({}, {"allow_diamond": True}, {"allow_diamond": True, "max_diamonds": 99}):
            game = Game()
            game.page["item_list"][0]["pay_type"] = 3
            result = self.run_task(game, options)
            self.assertFalse(result.ok)
            self.assertNotIn(13407, game.codes())
        game = Game()
        game.page["item_list"][0]["pay_type"] = 3
        result = self.run_task(game, {"allow_diamond": True, "max_diamonds": 100})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(game.balances["gold"], 9900)

    def test_diamond_budget_shared_between_gold_red_gold_and_event(self):
        game = Game()
        game.balances["red_gold"] = 1000
        game.page["item_list"][0]["pay_type"] = 3
        game.page["item_list"][1]["pay_type"] = 4
        result = self.run_task(game, {"items": "2:1,2:2", "allow_diamond": True, "max_diamonds": 150})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.balances["red_gold"], 1000)

    def test_ambiguous_diamond_currency15_is_never_guessed(self):
        game = Game()
        game.page["item_list"][0]["pay_type"] = 15
        result = self.run_task(game, {"allow_diamond": True, "max_diamonds": 1000})
        self.assertFalse(result.ok)
        self.assertNotIn(13407, game.codes())

    def test_bag_currency_shelf_and_net_overlap_credit_are_checked(self):
        game = Game()
        row = game.page["item_list"][0]
        row.update(pay_type=500202, price=50, item_id=500202, item_num=10)
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(game.bag[500202], 60)

    def test_preview_counts_zero_and_auto_reserves_with_global_max_items(self):
        game = Game()
        game.balances["hero_soul"] = 250
        result = E.run_exchange(game, {"dry_run": True, "types": [2], "max_items": 2})
        self.assertTrue(result.ok and result.skipped, result.detail)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(result.replies[0]["planned"]), 2)
        self.assertFalse(set(game.codes()) & {13407, 16661, 13405})

    def test_auto_execution_respects_global_item_limit_across_both_routes(self):
        game = Game()
        game.balances["hero_soul"] = 1000
        result = E.run_exchange(game, {"dry_run": False, "types": [2], "max_items": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.codes().count(13407) + game.codes().count(16661), 1)

    def test_insufficient_inventory_does_not_override_a_large_header_material(self):
        game = Game()
        game.bag[500202] = 1
        result = self.run_task(game, {"items": "evt:993066:1"})
        self.assertFalse(result.ok)
        self.assertNotIn(16661, game.codes())

    def test_expiry_between_preview_and_payment_is_not_renewed(self):
        game = Game()
        def change(code):
            if code == 10500 and game.codes().count(10500) == 2:
                game.timestamp += 3601
        game.on_send = change
        result = self.run_task(game, {"items": "evt:993066:1"})
        self.assertFalse(result.ok)
        self.assertNotIn(16661, game.codes())

    def test_explicit_quantity_is_clamped_to_quota_with_missing_units_reported(self):
        game = Game()
        game.balances["hero_soul"] = 1000
        result = self.run_task(game, {"items": "2:1*3"})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["units"], 2)
        self.assertEqual(result.replies[0]["pending"][0]["missing"], 1)
        self.assertEqual(game.codes().count(13407), 1)

    def test_default_preview_and_explicit_zero_no_io(self):
        game = Game()
        with patch.object(TF, "make_r", return_value=game):
            result = TF.mk_exchange().run(game.bot, {"params": {}, "log": lambda _: None})
        self.assertTrue(result.skipped, result.detail)
        self.assertFalse(set(game.codes()) & {13407, 16661})
        for params in ({"max_items": 0}, {"max_qty": 0}, {"auto": False}):
            game = Game()
            result = E.run_exchange(game, params)
            self.assertTrue(result.skipped)
            self.assertEqual(game.calls, [])

    def test_strict_list_parser_keeps_supported_formats_rejects_bad_or_duplicate(self):
        self.assertEqual(E.parse_plan("2:1*2，9:3@1,evt:993066:8x2"),
                         [("shelf", 2, 1, 2), ("shelf", 9, 3, 1), ("evt", 993066, 8, 2)])
        for text in ("bad", "2:1,garbage", "2:1*0", "2:1*-1", "2:1*51", "2:1:2", "2:1,2:1", "1:1", "2:1,"):
            with self.assertRaises(ValueError, msg=text):
                E.parse_plan(text)

    def test_invalid_options_rejected_before_network(self):
        for params in (False, [], {"dry_run": 1}, {"auto": "false"}, {"max_items": True},
                       {"max_qty": -1}, {"keep": "3:no"}, {"keep": "3:1,3:2"},
                       {"types": [2, 2]}, {"types": [True]}, {"items": "2:1*0"}):
            game = Game()
            self.assertFalse(E.run_exchange(game, params).ok, params)
            self.assertEqual(game.calls, [])

    def test_rejected_malformed_and_unknown_reads_are_not_empty_success(self):
        for command in (13403, 16660, 10500):
            for reply in (None, {}, {"_trailing": 0}):
                game = Game()
                game.overrides[command] = reply
                self.assertFalse(self.run_task(game).ok)
                self.assertNotIn(13407, game.codes())
        game = Game()
        game.overrides[13403] = lambda row: dict(row, code=0)
        self.assertFalse(self.run_task(game).ok)

    def test_locked_expired_or_unlimited_event_never_exchanges(self):
        for kind in ("locked", "expired", "unlimited", "no-material"):
            game = Game()
            event = game.events["holiday_exchanges"][0]
            row = event["exchange_list"][0]
            if kind == "locked":
                row["aim_args"] = [{"aim_args_key": 3, "aim_args_val": 0, "aim_args_str": ""}]
            elif kind == "expired":
                event["end_time"] = game.timestamp
            elif kind == "unlimited":
                row["limit_buy"] = 0
            else:
                game.bag[500202] = 0
            result = self.run_task(game, {"items": "evt:993066:1"})
            self.assertFalse(result.ok, (kind, result.detail))
            self.assertNotIn(16661, game.codes())

    def test_unknown_ack_rejected_and_wrong_id_stop_without_replay(self):
        for command, plan in ((13407, "2:1,2:2"), (16661, "evt:993066:1")):
            for kind in ("missing", "reject", "identity", "bool"):
                game = Game()
                def changed(row):
                    if kind == "reject":
                        row["code"] = 0
                    elif kind == "identity":
                        row["type" if command == 13407 else "bid"] += 1
                    else:
                        row["code"] = True
                    return row
                game.overrides[command] = None if kind == "missing" else changed
                result = self.run_task(game, {"items": plan})
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(game.codes().count(command), 1)

    def test_unchanged_quota_missing_income_or_debit_never_count(self):
        for plan in ("2:1", "evt:993066:1"):
            for kind in ("quota", "credit", "debit", "push"):
                game = Game()
                game.update = kind != "quota"
                game.credit = kind != "credit"
                game.debit = kind != "debit"
                game.push_assets = kind != "push"
                if plan.startswith("evt") and kind == "push":
                    game.events["holiday_exchanges"][0]["exchange_list"][0]["item_list"] = [{"bid": 3, "num": 10}]
                result = self.run_task(game, {"items": plan})
                self.assertFalse(result.ok, (plan, kind, result.detail))
                self.assertEqual(result.done, 0)
                self.assertTrue(result.replies[0]["unknownWrite"])

    def test_partial_confirmed_purchases_survive_second_unknown(self):
        game = Game()
        game.balances["hero_soul"] = 1000
        game.overrides[13407] = lambda row: row if game.codes().count(13407) == 1 else None
        result = self.run_task(game, {"items": "2:1,2:2"})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.codes().count(13407), 2)

    def test_price_or_aim_changed_during_resource_read_blocks_write(self):
        for plan in ("2:1", "evt:993066:1"):
            game = Game()
            def change(code):
                if code == 10500 and game.codes().count(10500) == 2:
                    game.page["item_list"][0]["price"] += 1
                    game.events["holiday_exchanges"][0]["exchange_list"][0]["expend_num"] += 1
            game.on_send = change
            self.assertFalse(self.run_task(game, {"items": plan}).ok)
            self.assertFalse(set(game.codes()) & {13407, 16661})

    def test_stop_role_socket_transport_and_day_change_keep_unknown_write(self):
        for kind in ("stop", "role", "socket", "transport", "day"):
            game, stopped = Game(), [False]
            def change(code):
                if code != 13407:
                    return
                if kind == "stop":
                    stopped[0] = True
                elif kind == "role":
                    game.bot.role["rid"] += 1
                elif kind == "socket":
                    game.sock = object()
                elif kind == "day":
                    game.timestamp += 86400
                else:
                    game._transport_err = "fixture"
            game.on_send = change
            result = self.run_task(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertTrue(result.replies[0]["unknownWrite"])
            self.assertEqual(game.codes().count(13407), 1)

    def test_all_package_paths_include_shared_module(self):
        import build_exe as B
        import build_release as BR
        self.assertIn("exchange_runtime", B.HIDDEN)
        self.assertIn("exchange_runtime.py", BR.RUNTIME)
        self.assertTrue(all("exchange_runtime.py" in row["files"] for row in BR._split_plan(verbose=False)))


class ExchangeMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_main_preview_and_positive_worker_preserve_options(self):
        game = Game()
        game.bot, self.bot.cli = self.bot, game
        self.connect_fixture()
        before, choices, results = deepcopy(self.window.params), self.window.checked_keys(), []
        self.window.task_batch_finished.connect(lambda mode, data: results.append(data))
        with patch.object(TF, "make_r", return_value=game):
            for preview in (True, False):
                count = len(results)
                params = deepcopy(before)
                params["exchange"] = {"dry_run": preview, "items": "2:1"}
                self.assertTrue(self.window._start_worker(["exchange"], action="run", params=params))
                self.spin(lambda: len(results) > count)
                result = results[-1]["exchange"]
                self.assertTrue(result.ok, result.detail)
                self.assertEqual(result.done, 0 if preview else 1)
        self.assertEqual(self.window.params, before)
        self.assertEqual(self.window.checked_keys(), choices)
        self.assertFalse(self.window.worker.isRunning())

    def test_main_stop_in_initial_query_never_exchanges(self):
        game = Game()
        game.bot, self.bot.cli = self.bot, game
        self.connect_fixture()
        entered, release, results = self.event(), self.event(), []
        game.on_send = lambda _: (entered.set(), release.wait(3))
        self.window.task_batch_finished.connect(lambda mode, data: results.append(data))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["exchange"], action="run", params={}))
            self.spin(entered.is_set)
            self.window.on_stop()
            release.set()
            self.spin(lambda: bool(results))
        self.assertFalse(results[-1]["exchange"].ok)
        self.assertEqual(game.codes(), [13403])
        self.assertFalse(self.window.worker.isRunning())


if __name__ == "__main__":
    unittest.main()
