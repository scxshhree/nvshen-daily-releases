"""Free quick-battle routes, fresh confirmation and registered GUI integration."""

from copy import deepcopy
from datetime import datetime, timedelta, timezone
from pathlib import Path
from types import SimpleNamespace
import sys
import unittest
from unittest.mock import patch

import daily_fixes as DF
import daily_rewards_runtime as R
import task_config as TC
import task_feature as TF
import task_runner as TR
from test_daily_gift import GiftSession


class QuickGame(GiftSession):
    def __init__(self, free=0, items=0):
        super().__init__()
        self.cli.codec = self.codec
        self.state = {field["name"]: 0 for field in self.codec.recv["13006"]}
        self.state.update(fast_combat_free_num=free, fast_combat_max=3)
        self.items, self.gold = items, 1000
        self.post = lambda: None
        self.assets_calls = 0
        self.asset_reply = None

    def bag(self):
        row = {field["name"]: ([] if field["type"] == "array" else 0)
               for field in self.codec.recv["10500"][2]["fields"]}
        row.update(id=1, base_id=10004, quantity=self.items)
        return {"volume": 100, "open_times": 0, "item_list": [row] if self.items else []}

    def assets(self, **kwargs):
        assert kwargs.get("refresh") is True
        self.assets_calls += 1
        return self.asset_reply if self.asset_reply is not None else {
            "gold": self.gold, "lev": 100, "coin": 1000, "activity": 100}

    def send(self, command, values=None, **kwargs):
        values = values or {}
        self.calls.append((command, deepcopy(values)))
        body = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], body)
        assert decoded == values and used == len(body)
        self.on_send(command)
        if command == 13006:
            return deepcopy(self.state)
        if command == 10500:
            return deepcopy(self.bag())
        if command == 13004:
            if self.update:
                if self.state["fast_combat_free_num"]:
                    self.state["fast_combat_free_num"] -= 1
                elif self.items:
                    self.items -= 1
                else:
                    raise AssertionError("Attempted implicit paid quick battle")
            self.post()
            return deepcopy(self.ack)
        raise AssertionError(command)


class QuickBattleTests(unittest.TestCase):
    def run_task(self, game, params=None, stop=None):
        if params is None:
            params = {"buy_50": False}
        elif isinstance(params, dict):
            params = dict({"buy_50": False}, **params)
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()["fastcombat"].run(game.bot, {
                "params": {"fastcombat": params}, "stop": stop, "log": lambda _: None})

    def writes(self, game):
        return [row for row in game.calls if row[0] == 13004]

    def test_free_first_then_actual_bag_items_and_idempotent_empty(self):
        game = QuickGame(2, 2)
        game.state.update(fast_combat_p_num=2, fast_combat_w_num=3, is_holiday=1)
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 4)
        self.assertEqual((result.replies[0]["free"], result.replies[0]["items"]), (2, 2))
        self.assertEqual([row["mode"] for row in result.replies if row.get("cmd") == 13004],
                         ["free", "free", "item", "item"])
        self.assertEqual(game.gold, 1000)
        self.assertEqual(len(self.writes(game)), 4)
        self.assertTrue(self.run_task(game).idle)

    def test_paid_used_counters_holiday_and_paid_max_never_authorize_execution(self):
        for paid, holiday, normal in ((0, 0, 0), (2, 3, 0), (2, 3, 3)):
            game = QuickGame()
            game.state.update(fast_combat_p_num=paid, fast_combat_w_num=holiday,
                              fast_combat_num=normal, is_holiday=1)
            result = self.run_task(game)
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.idle)
            self.assertEqual(game.calls, [(13006, {}), (10500, {})])
            self.assertEqual(game.assets_calls, 0)

    def test_maximum_bounds_zero_and_explicit_preview_preserve_resources(self):
        for options in ({"times": 0}, {"times": 3, "dry_run": True}):
            game = QuickGame(1, 2)
            result = self.run_task(game, options)
            self.assertTrue(result.skipped)
            self.assertEqual(self.writes(game), [])
            self.assertEqual((game.items, game.state["fast_combat_free_num"]), (2, 1))
            if options.get("times") == 0:
                self.assertEqual(game.calls, [])
        game = QuickGame(4, 9)
        result = self.run_task(game, {"times": 11})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 11)

    def test_invalid_options_send_nothing(self):
        for params in (False, [], {"times": True}, {"times": -1}, {"times": 12},
                       {"times": "5"}, {"dry_run": 1}, {"stop_on_empty": "false"}):
            game = QuickGame(1)
            self.assertFalse(self.run_task(game, params).ok, params)
            self.assertEqual(game.calls, [])

    def test_empty_setting_can_report_insufficient_without_spending(self):
        game = QuickGame()
        result = self.run_task(game, {"stop_on_empty": False})
        self.assertFalse(result.ok)
        self.assertEqual(self.writes(game), [])

    def test_missing_corrupt_and_impossible_state_prevent_writes(self):
        base = QuickGame(1).state
        for state in (None, {}, dict(base, fast_combat_free_num=True),
                      dict(base, is_holiday=2), dict(base, is_auto_combat=2),
                      dict(base, fast_combat_num=4), dict(base, auto_num=1),
                      dict(base, _trailing=0), dict(base, fast_combat_free_num=-1)):
            game = QuickGame(1)
            game.state = state
            self.assertFalse(self.run_task(game).ok, state)
            self.assertEqual(self.writes(game), [])

    def test_missing_corrupt_or_duplicate_bag_never_authorizes_item_use(self):
        base = QuickGame(items=1).bag()
        bad = deepcopy(base)
        bad["item_list"].append(deepcopy(bad["item_list"][0]))
        for bag in (None, {}, bad, dict(base, _dec_err="fixture")):
            game = QuickGame(items=1)
            game.bag = lambda: bag
            self.assertFalse(self.run_task(game).ok)
            self.assertEqual(self.writes(game), [])

    def test_multiple_unique_item_stacks_are_summed_but_other_items_do_not_count(self):
        game = QuickGame(items=2)
        bag = game.bag()
        second = deepcopy(bag["item_list"][0])
        second.update(id=2, quantity=3)
        bag["item_list"].append(second)
        self.assertEqual(R.quick_battle_items(game.codec, bag), 5)
        bag["item_list"][0]["base_id"] = 10002
        self.assertEqual(R.quick_battle_items(game.codec, bag), 3)

    def test_ack_alone_does_not_confirm_or_retry(self):
        game = QuickGame(2)
        game.update = False
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.writes(game)), 1)
        self.assertFalse(next(row for row in result.replies if row.get("cmd") == 13004)["confirmed"])

    def test_unknown_refused_or_incomplete_ack_stops_without_next_attempt(self):
        for ack in (None, {}, {"code": 0, "msg": ""}, {"code": True, "msg": ""},
                    {"code": 1}, {"code": 1, "msg": "", "_trailing": 0}):
            game = QuickGame(2)
            game.ack = ack
            result = self.run_task(game)
            self.assertFalse(result.ok, ack)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.writes(game)), 1)

    def test_exact_transition_rejects_paid_counter_or_other_state_changes(self):
        for field in ("fast_combat_num", "fast_combat_p_num", "fast_combat_w_num",
                      "fast_combat_max", "auto_num_max", "fast_combat_add_time"):
            game = QuickGame(2)
            game.post = lambda: game.state.__setitem__(field, game.state[field] + 1)
            result = self.run_task(game)
            self.assertFalse(result.ok, field)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.writes(game)), 1)

    def test_free_route_cannot_also_consume_item_and_item_route_must_consume_exactly_one(self):
        for free, update, delta in ((1, True, -1), (0, False, 0), (0, True, -1), (0, True, 1)):
            game = QuickGame(free, 3)
            game.update = update
            game.post = lambda: setattr(game, "items", game.items + delta)
            self.assertFalse(self.run_task(game).ok, (free, update, delta))
            self.assertEqual(len(self.writes(game)), 1)

    def test_fresh_preflight_change_stops_before_send(self):
        game = QuickGame(2)
        def change(command):
            if command == 13006 and len(game.calls) == 3:
                game.state["fast_combat_free_num"] -= 1
        game.on_send = change
        self.assertFalse(self.run_task(game).ok)
        self.assertEqual(self.writes(game), [])

    def test_diamond_decrease_rejects_even_otherwise_correct_transition(self):
        game = QuickGame(2)
        game.post = lambda: setattr(game, "gold", game.gold - 200)
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.writes(game)), 1)

    def test_bad_asset_snapshot_prevents_execution(self):
        for assets in ({}, {"gold": 1000}, {"gold": True, "lev": 1, "coin": 1, "activity": 1}):
            game = QuickGame(1)
            game.asset_reply = assets
            self.assertFalse(self.run_task(game).ok)
            self.assertEqual(self.writes(game), [])

    def test_confirmed_partial_work_survives_second_unknown_reply(self):
        game = QuickGame(3)
        def change(command):
            if command == 13004 and len(self.writes(game)) == 2:
                game.ack = None
        game.on_send = change
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["confirmed"], 1)
        self.assertEqual(len(self.writes(game)), 2)

    def test_stop_and_session_changes_block_queries_or_followups(self):
        for mode in ("stop", "reader", "bot", "socket", "disconnect", "role", "transport"):
            game = QuickGame(3)
            stopped = [False]
            def change(command):
                if command != 13004:
                    return
                if mode == "stop":
                    stopped[0] = True
                elif mode == "reader":
                    game.cli = object()
                elif mode == "bot":
                    game.bot.cli = object()
                elif mode == "socket":
                    game.cli.sock = object()
                elif mode == "disconnect":
                    game.cli.sock = None
                elif mode == "role":
                    game.bot.role["rid"] += 1
                else:
                    game.cli._transport_err = "fixture"
            game.on_send = change
            result = self.run_task(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok, mode)
            self.assertEqual(game.calls[-1][0], 13004)
            self.assertEqual(len(self.writes(game)), 1)
        game = QuickGame(3)
        self.assertFalse(self.run_task(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])

    def test_cross_day_stops_before_next_write(self):
        game = QuickGame(2)
        current = [datetime(2026, 10, 28, 23, 59, 59, tzinfo=timezone(timedelta(hours=8)))]
        clock = SimpleNamespace(now=lambda tz: current[0])
        game.post = lambda: current.__setitem__(0, current[0] + timedelta(seconds=2))
        with patch("datetime.datetime", clock):
            result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.writes(game)), 1)

    def test_send_exception_retains_one_unknown_attempt(self):
        game = QuickGame(2)
        def change(command):
            if command == 13004:
                raise OSError("fixture")
        game.on_send = change
        result = self.run_task(game)
        self.assertFalse(result.ok)
        attempt = next(row for row in result.replies if row.get("cmd") == 13004)
        self.assertIsNone(attempt["reply"])
        self.assertFalse(attempt["confirmed"])
        self.assertEqual(len(self.writes(game)), 1)

    def test_compatibility_entry_does_not_buy_high_price_tier(self):
        game = QuickGame()
        game.state.update(fast_combat_num=1, fast_combat_p_num=3, fast_combat_w_num=4, is_holiday=1)
        report = DF.fast_combat(game, max_buy_gold=999999)
        self.assertTrue(report["idle"])
        self.assertEqual(report["buy_gold"], 0)
        self.assertEqual(self.writes(game), [])

    def test_task_config_keeps_saved_preview_unmigrated_and_zero_valid(self):
        defaults = TC.defaults("fastcombat")
        self.assertNotIn("dry_run", defaults)
        self.assertEqual(defaults["times"], 5)
        self.assertTrue(TR.build_tasks()["fastcombat"].default)

    def test_native_source_names_paid_used_counts_and_bag_route(self):
        path = Path(__file__).resolve().parents[1] / "src_lua/game/battle_drama/view/battle_drama_quick_battle_window.lua"
        text = path.read_text(encoding="utf-8")
        for value in ("local fastbattle_item_id = 10004", " - self.quick_data.fast_combat_p_num",
                      " - self.quick_data.fast_combat_w_num", "fast_combat_free_num > 0"):
            self.assertIn(value, text)

    def test_transport_terminates_only_on_current_quick_reply(self):
        class Client:
            def send(self, *args):
                pass

            def pump(self, **kwargs):
                self.options = kwargs
                return [(13004, {"code": 1, "msg": ""})]
        client = Client()
        self.assertEqual(TF._ask(client, 13004, {}), {"code": 1, "msg": ""})
        self.assertTrue(client.options["until"](13004))
        self.assertFalse(client.options["until"](12741))

    def test_every_local_reply_roundtrips_native_codec(self):
        game = QuickGame(1, 1)
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        for row in result.replies[1:]:
            body = game.codec.enc_fields(game.codec.recv[str(row["cmd"])], row["reply"])
            self.assertEqual(game.codec.decode(row["cmd"], body), row["reply"])


class QuickBattleMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_actual_worker_uses_free_path_and_restores_controls(self):
        game = QuickGame(1)
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        results = []
        selection = self.window.checked_keys()
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        params = deepcopy(self.window.params)
        params["fastcombat"] = {"times": 5, "stop_on_empty": True, "buy_50": False}
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["fastcombat"], action="run", params=params))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(results[0]["fastcombat"].ok)
        self.assertEqual(results[0]["fastcombat"].done, 1)
        self.assertEqual(self.window.checked_keys(), selection)
        self.assertTrue(self.window.btn_start.isEnabled())
        self.assertFalse(self.window.worker.isRunning())
        self.bot.close.assert_not_called()


class QuickBattleEvidenceTests(unittest.TestCase):
    def setUp(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        import run_login_rewards_session as driver
        self.driver = driver
        self.game = QuickGame(1, 1)
        self.game.cli.frames = []
        self.guard = driver.QuickBattleGuard(True, 5)

    def snapshot(self):
        for command, value in ((13006, self.game.state), (10500, self.game.bag())):
            body = self.game.codec.enc_fields(self.game.codec.recv[str(command)], value)
            self.game.cli.frames.append((command, body))

    def test_guard_requires_real_free_then_item_and_cannot_repeat_snapshot(self):
        self.snapshot()
        self.guard.check(self.game.cli, 13004, b"")
        with self.assertRaises(PermissionError):
            self.guard.check(self.game.cli, 13004, b"")
        self.game.state["fast_combat_free_num"] = 0
        self.snapshot()
        self.guard.check(self.game.cli, 13004, b"")
        self.assertEqual(self.guard.sent, {(13004, 1), (13004, 2)})

    def test_guard_rejects_paid_counters_empty_stock_preview_and_wrong_body(self):
        self.game.state.update(fast_combat_free_num=0, fast_combat_p_num=3,
                               fast_combat_w_num=4, is_holiday=1)
        self.game.items = 0
        self.snapshot()
        for command, body in ((13004, b""), (13004, b"\0"), (13007, b"")):
            with self.assertRaises(PermissionError):
                self.guard.check(self.game.cli, command, body)
        with self.assertRaises(PermissionError):
            self.driver.QuickBattleGuard().check(self.game.cli, 13004, b"")
        self.assertEqual(self.guard.sent, set())

    def test_guard_rejects_missing_bad_latest_state_and_missing_bag(self):
        for frames in ([], [(13006, self.game.state)],
                       [(13006, {"_dec_err": "fixture"}), (10500, self.game.bag())]):
            self.game.cli.frames = frames
            with self.assertRaises(ValueError):
                self.guard.check(self.game.cli, 13004, b"")
        self.snapshot()
        self.game.cli.frames.append((13006, {}))
        with self.assertRaises(ValueError):
            self.guard.check(self.game.cli, 13004, b"")

    def test_guard_pins_socket_and_limits_total_without_replay(self):
        self.guard = self.driver.QuickBattleGuard(True, 1)
        self.snapshot()
        self.guard.check(self.game.cli, 13004, b"")
        self.game.state["fast_combat_free_num"] = 0
        self.snapshot()
        with self.assertRaises(PermissionError):
            self.guard.check(self.game.cli, 13004, b"")
        self.guard.maximum = 2
        self.game.cli.sock = object()
        with self.assertRaises(PermissionError):
            self.guard.check(self.game.cli, 13004, b"")

    def test_independent_report_verifies_real_counts_resources_and_assets(self):
        game = self.game
        result = R.run_quick_battle(game, {"buy_50": False})
        self.assertTrue(result.ok, result.detail)
        phase = {"ok": result.ok, "done": result.done, "verification": result.replies}
        sent = {(13004, n + 1) for n in range(result.done)}
        self.assertTrue(self.driver.quick_report_confirmed(
            game.codec, phase, game.state, game.bag(), game.gold, sent, result.done))
        for fault in ("unconfirmed", "counter", "assets", "wire"):
            changed = deepcopy(phase)
            writes = [row for row in changed["verification"] if row.get("cmd") == 13004]
            gold, count = game.gold, result.done
            if fault == "unconfirmed":
                writes[0]["confirmed"] = False
            elif fault == "counter":
                writes[0]["afterState"]["fast_combat_p_num"] += 1
            elif fault == "assets":
                gold -= 1
            else:
                count += 1
            self.assertFalse(self.driver.quick_report_confirmed(
                game.codec, changed, game.state, game.bag(), gold, sent, count), fault)

    def test_idle_independent_report_requires_same_complete_state_and_no_writes(self):
        game = QuickGame()
        result = R.run_quick_battle(game, {"buy_50": False})
        phase = {"ok": result.ok, "done": result.done, "verification": result.replies}
        self.assertTrue(self.driver.quick_report_confirmed(
            game.codec, phase, game.state, game.bag(), game.gold, set(), 0))
        changed = dict(game.state, fast_combat_w_num=1)
        self.assertFalse(self.driver.quick_report_confirmed(
            game.codec, phase, changed, game.bag(), game.gold, set(), 0))
        with self.assertRaises(ValueError):
            self.driver.QuickBattleGuard(True, 12)


if __name__ == "__main__":
    unittest.main()
