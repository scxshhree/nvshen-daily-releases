"""Read-only shop results never invent actions, closure or successful queries."""

from copy import deepcopy
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import sys
from pathlib import Path
import socket
import struct

import nvshen_bot as NB
import task_feature as TF
import task_runner as TR
from test_daily_gift import GiftSession


def shop_fixture(fields, populated=False):
    return {field["name"]: (
        [shop_fixture(field["fields"])] if populated else []
    ) if field["type"] == "array" else "" if field["type"] == "string" else 0
            for field in fields}


class ShopSession(GiftSession):
    def __init__(self, populated=False):
        super().__init__()
        self.cli.codec = self.codec
        self.values = {command: shop_fixture(self.codec.recv[str(command)], populated)
                       for _, command in TF.SHOP_QUERIES}
        self.values[16601] = None

    def send(self, command, values=None, **options):
        if command not in self.values or values:
            raise AssertionError("Only empty-body shop queries are allowed")
        self.calls.append((command, {}))
        self.on_send(command)
        return deepcopy(self.values[command])


class ShopQueryTests(unittest.TestCase):
    def run_shops(self, game, options=None, stop=None):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()["shops"].run(game.bot, {
                "params": {"shops": options}, "stop": stop, "log": lambda _: None})

    def test_all_seven_valid_empty_snapshots_are_idle_readonly_not_seven_actions(self):
        game = ShopSession()
        result = self.run_shops(game)
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual([cmd for cmd, _ in game.calls], [cmd for _, cmd in TF.SHOP_QUERIES])
        self.assertEqual(len(result.replies), 7)
        self.assertTrue(all(row["confirmed"] for row in result.replies))
        self.assertIn("7/7", result.detail)

    def test_all_seven_populated_snapshots_use_actual_codec_schemas(self):
        game = ShopSession(True)
        result = self.run_shops(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 0)
        for record in result.replies:
            fields = game.codec.recv[str(record["cmd"])]
            body = game.codec.enc_fields(fields, record["reply"])
            self.assertEqual(game.codec.decode(record["cmd"], body), record["reply"])

    def test_missing_all_replies_is_failure_not_idle_or_closed(self):
        game = ShopSession()
        game.values = dict.fromkeys(game.values)
        result = self.run_shops(game)
        self.assertFalse(result.ok)
        self.assertFalse(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(game.calls), 8)
        self.assertIn("0/7", result.detail)
        self.assertTrue(all(not row["confirmed"] for row in result.replies))

    def test_partial_failure_keeps_valid_pages_and_does_not_silently_drop_smashegg(self):
        game = ShopSession()
        game.values[16680] = None
        result = self.run_shops(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertIn("6/7", result.detail)
        self.assertIn("砸蛋", result.detail)
        self.assertEqual(game.calls[-2:], [(16680, {}), (16601, {})])
        self.assertEqual(sum(row["confirmed"] for row in result.replies), 6)

    def test_selected_subset_uses_actual_denominator_and_original_order(self):
        game = ShopSession()
        result = self.run_shops(game, {"only": ["砸蛋", "活动商城"]})
        self.assertTrue(result.ok)
        self.assertEqual(game.calls, [(16660, {}), (16680, {})])
        self.assertIn("2/2", result.detail)

    def test_legacy_names_and_traditional_names_resolve_to_same_readonly_routes(self):
        pairs = (("羽翼商店", "奪寶"), ("转盘", "轉盤"), ("花火大会", "花火大會"),
                 ("公会宝库", "公會寶庫"), ("自选礼包", "自選禮包"))
        for old, current in pairs:
            self.assertEqual(TF.selected_shop_queries({"only": [old]}),
                             TF.selected_shop_queries({"only": [current]}))

    def test_unknown_duplicate_or_wrong_typed_selection_fails_before_any_io(self):
        for options in (False, [], "", {"only": None}, {"only": "砸蛋"}, {"only": [1]},
                        {"only": ["bad"]}, {"only": ["砸蛋", "砸蛋"]},
                        {"only": ["羽翼商店", "奪寶"]}):
            game = ShopSession()
            result = self.run_shops(game, options)
            self.assertFalse(result.ok)
            self.assertEqual(game.calls, [])

    def test_missing_top_field_wrong_reply_extra_metadata_or_other_shape_is_failure(self):
        for value in ({}, [], True, {"list": []}, {"holiday_exchanges": None},
                      {"holiday_exchanges": [], "_trailing": 0},
                      {"holiday_exchanges": [], "_dec_err": False},
                      {"holiday_exchanges": [], "other": 0}):
            game = ShopSession()
            game.values[16660] = value
            result = self.run_shops(game, {"only": ["活動商城"]})
            self.assertFalse(result.ok)
            self.assertEqual(len(game.calls), 1)
            self.assertFalse(result.replies[0]["confirmed"])

    def test_nested_malformed_rows_strings_counts_and_bool_values_are_rejected(self):
        game = ShopSession(True)
        original = game.values[16660]
        mutations = [
            lambda value: value["holiday_exchanges"].__setitem__(0, None),
            lambda value: value["holiday_exchanges"][0].pop("need_id"),
            lambda value: value["holiday_exchanges"][0].update(bid=True),
            lambda value: value["holiday_exchanges"][0].update(end_time=-1),
            lambda value: value["holiday_exchanges"][0].update(need_id=2**32),
            lambda value: value["holiday_exchanges"][0].update(exchange_name=1),
            lambda value: value["holiday_exchanges"][0].update(exchange_list={}),
            lambda value: value["holiday_exchanges"][0].update(_dec_err="fixture"),
        ]
        for mutate in mutations:
            game.values[16660] = deepcopy(original)
            mutate(game.values[16660])
            result = self.run_shops(game, {"only": ["活動商城"]})
            self.assertFalse(result.ok)
        game.values[16660] = deepcopy(original)
        game.values[16660]["holiday_exchanges"][0]["exchange_name"] = "x" * 65536
        self.assertFalse(self.run_shops(game, {"only": ["活動商城"]}).ok)

    def test_missing_or_unsupported_schema_is_not_a_successful_read(self):
        for schema in (None, [], [{"name": "x", "type": "mystery"}]):
            game = ShopSession()
            game.cli.codec.recv["16660"] = schema
            game.values[16660] = {"x": 0}
            result = self.run_shops(game, {"only": ["活動商城"]})
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)

    def test_stop_before_query_sends_nothing(self):
        game = ShopSession()
        result = self.run_shops(game, stop=lambda: True)
        self.assertFalse(result.ok)
        self.assertEqual(game.calls, [])

    def test_stop_during_query_never_confirms_or_queries_another_shop(self):
        game = ShopSession()
        result = self.run_shops(game, stop=lambda: bool(game.calls))
        self.assertFalse(result.ok)
        self.assertEqual(len(game.calls), 1)
        self.assertFalse(result.replies[0]["confirmed"])

    def test_stop_after_confirmed_page_preserves_it_without_more_io(self):
        game = ShopSession()
        stopped = [False]
        with patch.object(TF, "make_r", return_value=game):
            result = TF.mk_shops().run(game.bot, {
                "stop": lambda: stopped[0], "log": lambda _: stopped.__setitem__(0, True)})
        self.assertFalse(result.ok)
        self.assertEqual(len(game.calls), 1)
        self.assertTrue(result.replies[0]["confirmed"])
        self.assertIn("1/7", result.detail)

    def test_reader_bot_socket_role_or_transport_change_never_confirms_inflight_reply(self):
        for target in ("reader", "bot", "socket", "disconnect", "role", "transport"):
            game = ShopSession()
            def sent(command):
                if target == "reader":
                    game.cli = SimpleNamespace(sock=object())
                elif target == "bot":
                    game.bot.cli = SimpleNamespace(sock=object())
                elif target == "socket":
                    game.cli.sock = object()
                elif target == "disconnect":
                    game.cli.sock = None
                elif target == "role":
                    game.bot.role["rid"] = 2
                else:
                    game.cli._transport_err = "fixture"
            game.on_send = sent
            result = self.run_shops(game)
            self.assertFalse(result.ok)
            self.assertEqual(len(game.calls), 1)
            self.assertFalse(result.replies[0]["confirmed"])

    def test_existing_transport_failure_sends_nothing(self):
        game = ShopSession()
        game.cli._transport_err = "fixture"
        result = self.run_shops(game)
        self.assertFalse(result.ok)
        self.assertEqual(game.calls, [])

    def test_send_exception_retains_attempt_and_stops_without_retry(self):
        game = ShopSession()
        def sent(command):
            raise OSError("fixture")
        game.on_send = sent
        result = self.run_shops(game)
        self.assertFalse(result.ok)
        self.assertEqual(len(game.calls), 1)
        self.assertIsNone(result.replies[0]["reply"])
        self.assertFalse(result.replies[0]["confirmed"])

    def test_validator_rejects_purchase_routes_even_with_valid_query_payload(self):
        game = ShopSession()
        for command in (16661, 27801, 26902, 30802, 16671, 27001, 16682):
            with self.assertRaises(ValueError):
                TF.validate_shop_reply(game.codec, command, {})

    def test_registered_default_is_not_added_to_short_daily(self):
        import daily_runtime as DR
        task = TR.build_tasks()["shops"]
        self.assertFalse(task.default)
        self.assertNotIn("shops", DR.SIMPLE_DAILY_FLOW)
        self.assertEqual(len(TF.selected_shop_queries()), 7)

    def test_missing_egg_reply_and_fresh_absent_entry_is_idle_not_query_success(self):
        game = ShopSession()
        game.values[16680] = None
        game.values[16601] = {"holiday_list": []}
        result = self.run_shops(game)
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertIn("6/7", result.detail)
        self.assertIn("当前未开放：砸蛋", result.detail)
        self.assertEqual(sum(row["confirmed"] for row in result.replies), 6)
        self.assertEqual(result.replies[-1]["availability"], "not-advertised")
        self.assertEqual(game.calls[-2:], [(16680, {}), (16601, {})])

    def test_advertised_native_panel_even_new_bid_keeps_missing_reply_a_failure(self):
        for bid in (93024, 999999):
            game = ShopSession()
            row = shop_fixture(game.codec.recv["16601"][0]["fields"])
            row.update(bid=bid, panel_type=109, remain_sec=100)
            game.values.update({16680: None, 16601: {"holiday_list": [row]}})
            result = self.run_shops(game, {"only": ["砸蛋"]})
            self.assertFalse(result.ok)
            self.assertFalse(result.idle)
            self.assertEqual(result.replies[0]["availability"], "advertised")
            self.assertEqual(game.calls, [(16680, {}), (16601, {})])

    def test_zero_remaining_advertised_egg_is_not_assumed_closed(self):
        game = ShopSession()
        row = shop_fixture(game.codec.recv["16601"][0]["fields"])
        row.update(bid=93024, panel_type=109, remain_sec=0)
        game.values.update({16680: None, 16601: {"holiday_list": [row]}})
        self.assertFalse(self.run_shops(game).ok)

    def test_malformed_or_duplicate_catalog_never_resolves_missing_query(self):
        game = ShopSession()
        row = shop_fixture(game.codec.recv["16601"][0]["fields"])
        row.update(bid=123, panel_type=16)
        for value in (None, {}, {"holiday_list": None}, {"holiday_list": [row, row]},
                      {"holiday_list": [dict(row, bid=True)]},
                      {"holiday_list": [dict(row, bid=93024, panel_type=16)]},
                      {"holiday_list": [], "_trailing": 0},
                      {"holiday_list": [dict(row, remain_sec=-1)]}):
            with self.subTest(value=value):
                game.values.update({16680: None, 16601: value})
                result = self.run_shops(game, {"only": ["砸蛋"]})
                self.assertFalse(result.ok)
                self.assertFalse(result.idle)
                self.assertEqual(result.done, 0)
                self.assertFalse(result.replies[0]["confirmed"])

    def test_malformed_egg_payload_is_not_relabelled_closed_by_catalog(self):
        game = ShopSession()
        game.values.update({16680: {}, 16601: {"holiday_list": []}})
        result = self.run_shops(game, {"only": ["砸蛋"]})
        self.assertFalse(result.ok)
        self.assertEqual(game.calls, [(16680, {})])

    def test_catalog_stop_or_identity_change_cannot_resolve_missing_query(self):
        for change in ("stop", "socket", "role", "transport"):
            game = ShopSession()
            game.values.update({16680: None, 16601: {"holiday_list": []}})
            stopped = [False]
            def sent(command):
                if command != 16601:
                    return
                if change == "stop":
                    stopped[0] = True
                elif change == "socket":
                    game.cli.sock = object()
                elif change == "role":
                    game.bot.role["rid"] = 2
                else:
                    game.cli._transport_err = "fixture"
            game.on_send = sent
            result = self.run_shops(game, {"only": ["砸蛋"]}, lambda: stopped[0])
            self.assertFalse(result.ok)
            self.assertNotEqual(result.replies[0]["availability"], "not-advertised")

    def test_real_codec_socket_queries_end_on_matching_reply_not_unrelated_or_old_frames(self):
        game = ShopSession(True)
        local, remote = socket.socketpair()
        client = NB.GameClient(game.codec, "fixture", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        client.frames = [(cmd, {"_dec_err": "old"}) for _, cmd in TF.SHOP_QUERIES]
        original, pump = client.send, client.pump
        calls, waits = [], []
        def send(command, values=None, **options):
            self.assertIn(command, game.values)
            self.assertFalse(values)
            original(command, values, sign=False)
            calls.append(command)
            unrelated = game.codec.enc_fields(game.codec.recv["20300"], {"activity_box": []})
            body = game.codec.enc_fields(game.codec.recv[str(command)], game.values[command])
            remote.sendall(struct.pack(">IH", len(unrelated) + 2, 20300) + unrelated
                           + struct.pack(">IH", len(body) + 2, command) + body)
        def receive(**options):
            waits.append((calls[-1], options.get("until")))
            return pump(**options)
        client.send, client.pump = send, receive
        bot = SimpleNamespace(cli=client, role=game.bot.role)
        with patch.object(TF.RShim, "MIN_GAP", 0):
            result = TF.mk_shops().run(bot, {"log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 0)
        self.assertEqual(calls, [code for _, code in TF.SHOP_QUERIES])
        self.assertEqual(len(waits), 7)
        for command, until in waits:
            self.assertTrue(callable(until))
            self.assertTrue(until(command))
            self.assertFalse(until(20300))

    def test_missing_current_reply_never_uses_earlier_matching_cached_frame(self):
        game = ShopSession()
        local, remote = socket.socketpair()
        client = NB.GameClient(game.codec, "fixture", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        client.frames = [(16680, game.values[16680])]
        body = game.codec.enc_fields(game.codec.recv["20300"], {"activity_box": []})
        remote.sendall(struct.pack(">IH", len(body) + 2, 20300) + body)
        with patch.object(client, "send"):
            value = TF._ask(client, 16680, {}, secs=0.02)
        self.assertIsNone(value)
        self.assertEqual(client.frames[0], (16680, game.values[16680]))


class ShopMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_actual_main_worker_displays_partial_failure_and_preserves_selection(self):
        game = ShopSession()
        game.values[16680] = None
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        selection = self.window.checked_keys()
        results = []
        self.window.task_batch_finished.connect(lambda mode, values: results.append((mode, values)))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["shops"], action="run"))
            self.spin(lambda: bool(results))
        result = results[0][1]["shops"]
        self.assertFalse(result.ok)
        self.assertFalse(result.idle)
        self.assertEqual(result.done, 0)
        self.assertIn("6/7", result.detail)
        self.assertEqual(len(game.calls), 8)
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())
        self.assertEqual(self.window.checked_keys(), selection)
        self.bot.close.assert_not_called()

    def test_actual_main_worker_displays_catalog_confirmed_inactive_without_new_actions(self):
        game = ShopSession()
        game.values.update({16680: None, 16601: {"holiday_list": []}})
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        selection = self.window.checked_keys()
        results = []
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["shops"], action="run"))
            self.spin(lambda: bool(results))
        result = results[0]["shops"]
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertIn("6/7", result.detail)
        self.assertIn("当前未开放：砸蛋", result.detail)
        self.assertFalse(result.replies[-1]["confirmed"])
        self.assertEqual(len(game.calls), 8)
        self.assertEqual(self.window.checked_keys(), selection)
        self.assertFalse(self.window.worker.isRunning())
        self.bot.close.assert_not_called()

    def test_actual_main_stop_during_read_keeps_worker_lock_until_finished(self):
        game = ShopSession()
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        entered, release = self.event(), self.event()
        def sent(command):
            entered.set()
            release.wait(4)
        game.on_send = sent
        results = []
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.window._start_worker(["shops"], action="run")
            self.spin(entered.is_set)
            self.window.on_stop()
            self.assertFalse(self.window.btn_start.isEnabled())
            release.set()
            self.spin(lambda: bool(results))
        self.assertFalse(results[0]["shops"].ok)
        self.assertFalse(results[0]["shops"].replies[0]["confirmed"])
        self.assertEqual(len(game.calls), 1)
        self.assertTrue(self.window.btn_start.isEnabled())
        self.bot.close.assert_not_called()


class ShopClassificationTests(unittest.TestCase):
    def test_driver_preserves_missing_seventh_query_as_unconfirmed(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from run_login_rewards_session import shop_classification
        game = ShopSession()
        values = {str(code): game.values[code] for _, code in TF.SHOP_QUERIES}
        values["16680"] = None
        classified = shop_classification(game.codec, values)
        self.assertEqual(sum(classified.values()), 6)
        self.assertFalse(classified["16680"])
        del values["16680"]
        with self.assertRaises(ValueError):
            shop_classification(game.codec, values)


if __name__ == "__main__":
    unittest.main()
