"""Bounded daily tower sweeps and purchase confirmation; no live spending."""

from copy import deepcopy
import itertools
from pathlib import Path
import tempfile
import json
import subprocess
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import daily_fixes as DF
import task_feature as TF
import task_runner as TR
from test_daily_gift import GiftSession
from test_shop_queries import shop_fixture


class TowerGame(GiftSession):
    identities = itertools.count(1000)

    def __init__(self, count=2, bought=0, progress=0):
        super().__init__()
        self.bot.role["rid"] = next(self.identities)
        self.cli.codec, self.cli.frames = self.codec, []
        self.timestamp = 1793224800
        self.cli.now = lambda: self.timestamp
        self.info = {"result": 1, "msg": "", "max_tower": 100,
                     "count": count, "buy_count": bought, "award_list": []}
        self.progress = progress
        self.money = shop_fixture(self.codec.recv["10302"])
        self.money.update(gold=1000, red_gold=0, coin=1000, activity=100)
        self.change = True
        self.override = lambda command, reply: reply

    def assets(self, **options):
        return deepcopy(self.money)

    def send(self, command, values=None, **options):
        values = values or {}
        self.calls.append((command, deepcopy(values)))
        if len(self.calls) > 100:
            raise RuntimeError("Unbounded legacy fixture loop")
        self.on_send(command)
        if command == 11320:
            reply = self.info
        elif command == 10400:
            reply = shop_fixture(self.codec.recv["10400"])
            fields = next(field["fields"] for field in self.codec.recv["10400"]
                          if field["name"] == "quest_list")
            rows = []
            for qid in TF.QUEST_ACT:
                row = shop_fixture(fields)
                progress_fields = next(field["fields"] for field in fields if field["name"] == "progress")
                progress = shop_fixture(progress_fields)
                progress.update(value=self.progress, target_val=3)
                row.update(id=qid, finish=2 if qid != 90012 or self.progress >= 3 else 0,
                           progress=[progress] if qid == 90012 else [])
                rows.append(row)
            reply["quest_list"] = rows
        elif command == 20030:
            reply = {"is_in_combat": 0}
        elif command in (11324, 11321):
            if self.change:
                if command == 11321:
                    self.info["count"] += 1
                    self.info["buy_count"] += 1
                    self.money["gold"] -= 20
                    self.cli.frames.append((10302, deepcopy(self.money)))
                else:
                    if self.info["count"] <= 0:
                        raise AssertionError("Implicit paid sweep prohibited")
                    self.info["count"] -= 1
                    self.progress += 1
            reply = {key: self.info[key] for key in ("result", "msg", "count", "buy_count")}
        else:
            raise AssertionError("No battle, reward claim or unrelated operation")
        return deepcopy(self.override(command, deepcopy(reply)))


class TowerRegressionTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        item = patch.object(DF, "TOWER_RECEIPT_DIR", Path(folder.name) / "receipts")
        item.start()
        self.addCleanup(item.stop)

    def run_task(self, game, params=None, stop=None):
        with patch.object(TF, "make_r", return_value=game), patch.object(DF.time, "sleep"):
            return TR._mk_tower2().run(game.bot, {
                "params": {"tower": params}, "stop": stop, "log": lambda _: None})

    def test_stop_before_start_does_not_query_or_write(self):
        game = TowerGame()
        result = self.run_task(game, stop=lambda: True)
        self.assertFalse(result.ok)
        self.assertEqual(game.calls, [])

    def test_unchanged_counter_ack_fails_after_one_write_not_an_unbounded_loop(self):
        game = TowerGame()
        game.change = False
        result = self.run_task(game, {"max_buy": 0})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual([cmd for cmd, _ in game.calls].count(11324), 1)

    def test_unknown_paid_sweep_preserves_two_free_but_not_whole_task_success(self):
        game = TowerGame()
        game.override = lambda cmd, reply: None if cmd == 11324 and game.info["buy_count"] else reply
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 2)

    def test_completed_daily_does_not_sweep_or_buy_again(self):
        game = TowerGame(progress=3)
        result = self.run_task(game)
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertFalse({11321, 11324} & {cmd for cmd, _ in game.calls})

    def test_two_free_one_purchase_three_confirmations_and_repeat_is_idle(self):
        game = TowerGame()
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        proof = result.replies[0]
        self.assertEqual((proof["bought"], proof["gold_used"]), (1, 20))
        self.assertFalse(proof["unknownWrite"])
        self.assertEqual((game.info["count"], game.info["buy_count"], game.progress, game.money["gold"]),
                         (0, 1, 3, 980))
        self.assertTrue(self.run_task(game).idle)
        self.assertEqual([cmd for cmd, _ in game.calls].count(11324), 3)
        self.assertEqual([cmd for cmd, _ in game.calls].count(11321), 1)

    def test_zero_budget_free_only_and_explicit_one_sweep_are_preserved(self):
        game = TowerGame()
        result = self.run_task(game, {"max_buy": 0})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertNotIn(11321, [cmd for cmd, _ in game.calls])
        game = TowerGame()
        result = self.run_task(game, {"times": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.info["count"], 1)

    def test_zero_sweep_and_preview_never_write(self):
        for params in ({"times": 0}, {"dry_run": True}):
            game = TowerGame()
            result = self.run_task(game, params)
            self.assertTrue(result.ok)
            self.assertTrue(result.skipped)
            self.assertEqual(result.done, 0)
            self.assertFalse({11321, 11324} & {cmd for cmd, _ in game.calls})
            if params.get("times") == 0:
                self.assertEqual(game.calls, [])
        self.assertFalse(DF.TOWER_RECEIPT_DIR.exists())

    def test_invalid_parameters_never_query_or_write(self):
        for params in (False, [], {"times": True}, {"times": -1}, {"times": 4},
                       {"max_buy": True}, {"max_buy": 2}, {"dry_run": "false"},
                       {"daily_only": 1}, {"sweep_to": True}, {"mode": "challenge"}):
            game = TowerGame()
            self.assertFalse(self.run_task(game, params).ok, params)
            self.assertEqual(game.calls, [])

    def test_uncleared_target_is_not_replaced_with_a_challenge(self):
        game = TowerGame()
        result = self.run_task(game, {"sweep_to": 101})
        self.assertFalse(result.ok)
        self.assertFalse({11321, 11322, 11324} & {cmd for cmd, _ in game.calls})

    def test_invalid_or_refused_state_cannot_authorize_purchase_or_sweep(self):
        for value in (None, {}, dict(TowerGame().info, result=0),
                      dict(TowerGame().info, result=True), dict(TowerGame().info, count=6),
                      dict(TowerGame().info, buy_count=4), dict(TowerGame().info, _trailing=0),
                      dict(TowerGame().info, award_list=[{"id": 1, "status": 0}] * 2)):
            game = TowerGame()
            game.override = lambda cmd, reply: value if cmd == 11320 else reply
            self.assertFalse(self.run_task(game).ok)
            self.assertFalse({11321, 11324} & {cmd for cmd, _ in game.calls})

    def test_incomplete_or_duplicate_daily_rows_never_write(self):
        for value in ({}, {"quest_list": []}, {"quest_list": [{"id": 90012, "finish": 0, "progress": []}]},
                      {"quest_list": [{"id": 90012, "finish": 0, "progress": [
                          {"value": 0, "target_val": 3}]}] * 2}):
            game = TowerGame()
            game.override = lambda cmd, reply: value if cmd == 10400 else reply
            self.assertFalse(self.run_task(game).ok)
            self.assertFalse({11321, 11324} & {cmd for cmd, _ in game.calls})

    def test_unknown_write_fences_new_session_and_next_day_without_queries(self):
        game = TowerGame()
        game.override = lambda cmd, reply: None if cmd == 11324 else reply
        self.assertFalse(self.run_task(game).ok)
        role = tuple(game.bot.role[key] for key in ("rid", "srv_id", "name"))
        self.assertEqual(DF._tower_saved(role)["pending"]["command"], 11324)
        replacement = TowerGame()
        replacement.bot.role = deepcopy(game.bot.role)
        replacement.timestamp += 86400
        result = self.run_task(replacement)
        self.assertFalse(result.ok)
        self.assertTrue(result.replies[0]["unknownWrite"])
        self.assertEqual(replacement.calls, [])
        code = ("import sys,json;from pathlib import Path;import daily_fixes as d;"
                "d.TOWER_RECEIPT_DIR=Path(sys.argv[1]);"
                "assert d._tower_saved(json.loads(sys.argv[2]))['pending']['command']==11324")
        check = subprocess.run([sys.executable, "-X", "utf8", "-c", code,
                                str(DF.TOWER_RECEIPT_DIR), json.dumps(role)],
                               capture_output=True, timeout=15)
        self.assertEqual(check.returncode, 0, check.stderr.decode("utf-8"))

    def test_partial_first_free_confirmation_survives_second_unknown(self):
        game = TowerGame()
        game.override = lambda cmd, reply: None if cmd == 11324 and game.progress == 2 else reply
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertTrue(result.replies[0]["unknownWrite"])
        self.assertNotIn(11321, [cmd for cmd, _ in game.calls])

    def test_explicit_rejection_clears_pending_only_when_state_and_money_unchanged(self):
        for changes in (False, True):
            game = TowerGame()
            game.change = changes
            game.override = lambda cmd, reply: dict(reply, result=0) if cmd == 11324 else reply
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(result.replies[0]["unknownWrite"], changes)
            pending = DF._tower_saved((game.bot.role["rid"], "fixture"))["pending"]
            self.assertEqual(pending is not None, changes)
            self.assertEqual([cmd for cmd, _ in game.calls].count(11324), 1)

    def test_no_purchase_when_second_daily_buy_budget_or_money_disallows_it(self):
        for bought, gold in ((1, 1000), (0, 19)):
            game = TowerGame(count=0, bought=bought)
            game.money["gold"] = gold
            result = self.run_task(game)
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.idle)
            self.assertNotIn(11321, [cmd for cmd, _ in game.calls])
        game = TowerGame(count=0)
        game.money["red_gold"] = 1
        self.assertFalse(self.run_task(game).ok)
        self.assertNotIn(11321, [cmd for cmd, _ in game.calls])

    def test_bad_paid_counter_or_missing_push_does_not_authorize_sweep(self):
        for kind in ("counter", "cost", "push"):
            game = TowerGame(count=0)
            original = game.send
            def send(cmd, values=None, **options):
                reply = original(cmd, values, **options)
                if cmd == 11321:
                    if kind == "counter":
                        game.info["count"] = 2
                    elif kind == "cost":
                        game.money["gold"] -= 10
                    else:
                        game.cli.frames.clear()
                return reply
            game.send = send
            result = self.run_task(game)
            self.assertFalse(result.ok, kind)
            self.assertTrue(result.replies[0]["unknownWrite"])
            self.assertEqual(result.done, 0)
            self.assertNotIn(11324, [cmd for cmd, _ in game.calls])

    def test_socket_role_stop_or_day_change_during_write_retains_unknown(self):
        for kind in ("socket", "role", "stop", "day"):
            game, stopped = TowerGame(), [False]
            def sent(cmd):
                if cmd != 11324:
                    return
                if kind == "socket":
                    game.cli.sock = object()
                elif kind == "role":
                    game.bot.role["rid"] += 100000
                elif kind == "stop":
                    stopped[0] = True
                else:
                    game.timestamp += 86400
            game.on_send = sent
            result = self.run_task(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertTrue(result.replies[0]["unknownWrite"])
            self.assertEqual([cmd for cmd, _ in game.calls].count(11324), 1)

    def test_reservation_disk_error_prevents_first_write(self):
        game = TowerGame()
        with patch.object(DF.os, "fsync", side_effect=OSError("fixture")):
            result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertFalse({11321, 11324} & {cmd for cmd, _ in game.calls})

    def test_busy_battle_never_exits_or_sweeps(self):
        game = TowerGame()
        game.override = lambda cmd, reply: {"is_in_combat": 1} if cmd == 20030 else reply
        self.assertFalse(self.run_task(game).ok)
        self.assertFalse({11321, 11324, 20008, 20062} & {cmd for cmd, _ in game.calls})

    def test_fast_alias_passes_stop_and_canonical_parameters(self):
        import fast_runner as FR
        game = TowerGame()
        with patch.object(TF, "make_r", return_value=game):
            result = FR._run_fx_result("fx_tower", game.bot,
                                      {"tower": {"times": 0, "max_buy": 0}}, stop=lambda: False)
        self.assertTrue(result.skipped)
        self.assertEqual(game.calls, [])
        with patch.object(TF, "make_r", return_value=game):
            result = FR._run_fx_result("fx_tower", game.bot, {"tower": {}}, stop=lambda: True)
        self.assertFalse(result.ok)
        self.assertEqual(game.calls, [])

    def test_lock_and_corrupt_receipt_block_before_network(self):
        game = TowerGame()
        role = (game.bot.role["rid"], "fixture")
        with DF._tower_receipt(role):
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(game.calls, [])
        path = DF._tower_receipt_path(role)
        path.write_text('{"version":1,"role":[1,"other"],"pending":{}}', encoding="utf-8")
        self.assertFalse(self.run_task(game).ok)
        self.assertEqual(game.calls, [])
        self.assertFalse(path.with_suffix(".lock").exists())

    def test_reward_list_order_does_not_change_native_state_identity(self):
        game = TowerGame()
        game.info["award_list"] = [{"id": 1, "status": 2}, {"id": 2, "status": 0}]
        previous = game.override
        count = []
        def reply(cmd, value):
            if cmd == 11320:
                count.append(1)
                if len(count) % 2:
                    value["award_list"].reverse()
            return previous(cmd, value)
        game.override = reply
        self.assertTrue(self.run_task(game).ok)

    def test_daily_decoder_metadata_zero_does_not_authorize_write(self):
        game = TowerGame()
        game.override = lambda cmd, reply: dict(reply, _trailing=0) if cmd == 10400 else reply
        self.assertFalse(self.run_task(game).ok)
        self.assertFalse({11321, 11324} & {cmd for cmd, _ in game.calls})

    def test_native_constants_and_gui_controls_match_user_budget(self):
        from parse_proto_mate import parse
        text = (Path(__file__).resolve().parents[1] / "src_lua/config/star_tower_data.lua").read_text(encoding="utf-8")
        start = text.index("Config.StarTowerData.data_tower_buy =")
        table, _ = parse(text, text.index("{", start))
        self.assertEqual(table[1]["expend"], [[15, DF.TOWER_BUY_GOLD]])
        import task_config as TC
        defaults = TC.defaults("tower")
        self.assertEqual((defaults["times"], defaults["max_buy"], defaults["daily_only"]), (3, 1, True))
        self.assertEqual(TC.TASK_PARAMS["tower"]["title"], "通天塔设置")


class TowerMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    connect_fixture = _Base.connect_fixture

    def test_actual_main_stop_during_preflight_never_writes_or_reports_idle(self):
        game = TowerGame()
        game.bot, self.bot.cli = self.bot, game.cli
        self.connect_fixture()
        fixture = TowerRegressionTests()
        fixture.setUp()
        self.addCleanup(fixture.doCleanups)
        results = []
        self.window.task_batch_finished.connect(lambda mode, value: results.append(value))
        game.on_send = lambda cmd: setattr(self.window.worker, "_stop", True) if cmd == 11320 else None
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["tower"], action="run", params={"tower": {}}))
            self.spin(lambda: len(results) == 1)
        self.assertFalse(results[0]["tower"].ok)
        self.assertFalse(results[0]["tower"].idle)
        self.assertEqual(results[0]["tower"].done, 0)
        self.assertFalse({11321, 11324} & {cmd for cmd, _ in game.calls})
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())


if __name__ == "__main__":
    unittest.main()
