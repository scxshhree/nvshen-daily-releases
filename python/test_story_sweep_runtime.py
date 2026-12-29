"""Native story sweep fields, quota/payment fences, reward proofs and Qt entry."""

from copy import deepcopy
import itertools
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import story_sweep_runtime as S
import task_feature as TF
import task_runner as TR
from test_daily_gift import GiftSession
from test_shop_queries import shop_fixture


class StoryGame(GiftSession):
    identities = itertools.count(100)

    def __init__(self, used=0, stage_used=0):
        super().__init__()
        self.bot.role["rid"] = next(self.identities)
        self.cli.codec, self.cli.frames = self.codec, []
        self.timestamp = 1793224800
        self.cli.now = lambda: self.timestamp
        self.base = {"mode": 1, "chapter_id": 1, "dun_id": 10030, "status": 2,
                     "is_first": 1, "cool_time": 0, "max_dun_id": 10020, "auto_num": used,
                     "auto_num_max": 10, "mode_list": [{"mode": 1, "chapter_list": [{
                         "chapter_id": 1, "status": 0, "dun_list": [
                             {"dun_id": 10020, "status": 3, "cool_time": 0, "auto_num": stage_used},
                             {"dun_id": 10030, "status": 2, "cool_time": 0, "auto_num": 0}]}]}]}
        self.quick = shop_fixture(self.codec.recv["13006"])
        self.quick.update(auto_num=used, auto_num_max=10)
        self.money = shop_fixture(self.codec.recv["10302"])
        self.money.update(gold=1000, red_gold=100, coin=1000)
        self.items = {10003: 10}
        self.awards = [{"bid": 1, "num": 10}, {"bid": 10403, "num": 2}]
        self.after_change = lambda: None
        self.override = lambda cmd, reply: reply

    def row(self):
        return self.base["mode_list"][0]["chapter_list"][0]["dun_list"][0]

    def assets(self, **kwargs):
        return deepcopy(self.money)

    def send(self, command, values=None, **kwargs):
        values = values or {}
        self.calls.append((command, deepcopy(values)))
        self.on_send(command)
        encoded = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], encoded)
        assert decoded == values and used == len(encoded)
        if command == 13000:
            reply = self.base
        elif command == 13006:
            reply = self.quick
        elif command in (10500, 10501, 10502, 10503):
            reply = shop_fixture(self.codec.recv[str(command)])
            reply["item_list"] = []
            if command == 10500:
                fields = next(field["fields"] for field in self.codec.recv[str(command)]
                              if field["name"] == "item_list")
                for bid, count in self.items.items():
                    row = shop_fixture(fields)
                    row.update(id=bid, base_id=bid, quantity=count)
                    reply["item_list"].append(row)
        elif command == 20030:
            reply = {"is_in_combat": 0}
        elif command == 13005:
            if self.base["auto_num"] >= 3:
                self.items[10003] -= 1
            self.base["auto_num"] += 1
            self.quick["auto_num"] += 1
            self.row()["auto_num"] += 1
            for award in self.awards:
                if award["bid"] == 1:
                    self.money["coin"] += award["num"]
                else:
                    self.items[award["bid"]] = self.items.get(award["bid"], 0) + award["num"]
            self.cli.frames.append((10302, deepcopy(self.money)))
            self.after_change()
            reply = {"code": 1, "msg": "", "dun_id": values["dun_id"], "num": 1,
                     "items": self.awards}
        else:
            raise AssertionError("Unrelated tower/battle/purchase command")
        return deepcopy(self.override(command, deepcopy(reply)))


class StorySweepTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        storage = patch.object(S, "RECEIPT_DIR", Path(folder.name) / "receipts")
        storage.start()
        self.addCleanup(storage.stop)
        self.rules = {"free": 3, "daily": 10, "perStage": 5, "ticket": 10003,
                      "stages": {10020: {"name": "fixture", "boss": True, "mode": 1, "chapter": 1},
                                 10030: {"name": "next", "boss": False, "mode": 1, "chapter": 1}}}
        item = patch.object(S, "load_rules", return_value=self.rules)
        item.start()
        self.addCleanup(item.stop)

    def run_sweep(self, game, params=None, stop=None):
        return S.run_sweep(game, {"dry_run": False, **(params or {})}, stop=stop)

    def commands(self, game):
        return [code for code, _ in game.calls]

    def test_free_native_sweep_never_calls_tower_and_verifies_all_rewards(self):
        game = StoryGame()
        result = self.run_sweep(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.row()["auto_num"], 1)
        self.assertEqual(game.items[10003], 10)
        self.assertEqual(result.replies[0]["free"], 1)
        self.assertEqual(result.replies[0]["tickets"], 0)
        self.assertNotIn(11324, self.commands(game))
        self.assertEqual([v for c, v in game.calls if c == 13005], [{"dun_id": 10020, "num": 1}])

    def test_multiple_free_stops_before_spending_ticket_by_default(self):
        game = StoryGame()
        result = self.run_sweep(game, {"times": 99})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual(game.items[10003], 10)

    def test_ticket_opt_in_and_insufficient_tickets_never_use_diamonds(self):
        game = StoryGame(used=3)
        result = self.run_sweep(game, {"allow_tickets": True, "times": 2})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(game.items[10003], 8)
        game = StoryGame(used=3)
        game.items[10003] = 0
        self.assertTrue(self.run_sweep(game, {"allow_tickets": True}).idle)
        self.assertNotIn(13005, self.commands(game))
        self.assertEqual(game.money["gold"], 1000)

    def test_global_and_stage_limits_stop_without_other_stage_fallback(self):
        for used, stage, expected in ((10, 0, 0), (0, 5, 0), (0, 4, 1)):
            game = StoryGame(used, stage)
            result = self.run_sweep(game, {"times": 9})
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, expected)

    def test_preview_and_explicit_zero_never_sweep(self):
        for params in (None, {"dry_run": True}, {"dry_run": False, "times": 0}):
            game = StoryGame()
            result = S.run_sweep(game, params)
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.skipped)
            self.assertNotIn(13005, self.commands(game))
            if params and params.get("times") == 0:
                self.assertEqual(game.calls, [])
        self.assertFalse(S.RECEIPT_DIR.exists())

    def test_current_uncleared_stage_does_not_fallback_to_highest(self):
        game = StoryGame()
        self.assertTrue(self.run_sweep(game, {"use_max": False}).idle)
        self.assertNotIn(13005, self.commands(game))

    def test_bad_parameters_fail_before_network(self):
        for params in ([], False, {"times": True}, {"times": -1}, {"times": 100},
                       {"dry_run": 1}, {"use_max": "yes"}, {"allow_tickets": 1}):
            game = StoryGame()
            self.assertFalse(S.run_sweep(game, params).ok)
            self.assertEqual(game.calls, [])

    def test_missing_bad_or_boolean_native_state_never_mutates(self):
        for bad in (None, {}, {"_trailing": 1}):
            game = StoryGame()
            game.override = lambda command, reply: bad if command == 13000 else reply
            self.assertFalse(self.run_sweep(game).ok)
            self.assertNotIn(13005, self.commands(game))
        game = StoryGame()
        game.base["auto_num"] = True
        self.assertFalse(self.run_sweep(game).ok)

    def test_unknown_duplicate_or_wrong_mode_rows_prevent_mutation(self):
        for change in ("duplicate", "unknown", "mode", "status"):
            game = StoryGame()
            if change == "duplicate":
                game.base["mode_list"][0]["chapter_list"][0]["dun_list"].append(deepcopy(game.row()))
            elif change == "unknown":
                game.row()["dun_id"] = 999
            elif change == "mode":
                game.base["mode_list"][0]["mode"] = 2
            else:
                game.row()["status"] = 4
            self.assertFalse(self.run_sweep(game).ok)
            self.assertNotIn(13005, self.commands(game))

    def test_disagreeing_native_quota_never_sends(self):
        game = StoryGame()
        game.quick["auto_num"] = 1
        self.assertFalse(self.run_sweep(game).ok)
        self.assertNotIn(13005, self.commands(game))

    def test_bad_rejected_unknown_wrong_identity_or_wrong_quantity_ack_never_replays(self):
        for ack in (None, {}, {"code": 0, "msg": "", "dun_id": 10020, "num": 1, "items": []},
                    {"code": 255, "msg": "", "dun_id": 10020, "num": 1, "items": []},
                    {"code": 1, "msg": "", "dun_id": 10030, "num": 1, "items": []},
                    {"code": 1, "msg": "", "dun_id": 10020, "num": 2, "items": []}):
            game = StoryGame()
            game.override = lambda command, reply: ack if command == 13005 else reply
            result = self.run_sweep(game, {"times": 3})
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.commands(game).count(13005), 1)

    def test_no_counter_progress_or_item_credit_or_unplanned_diamond_debit_is_failure(self):
        for change in ("counter", "item", "diamond", "no-push"):
            game = StoryGame()
            def changed():
                if change == "counter":
                    game.row()["auto_num"] -= 1
                elif change == "item":
                    game.items[10403] -= 1
                elif change == "diamond":
                    game.money["gold"] -= 1
                else:
                    game.cli.frames.clear()
            game.after_change = changed
            result = self.run_sweep(game)
            self.assertFalse(result.ok, change)
            self.assertTrue(result.replies[0]["unknownWrite"])
            self.assertEqual(result.done, 0)

    def test_partial_confirmations_preserved_when_second_send_is_unknown(self):
        game = StoryGame()
        game.override = lambda command, reply: (
            None if command == 13005 and game.base["auto_num"] == 2 else reply)
        result = self.run_sweep(game, {"times": 3})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.commands(game).count(13005), 2)

    def test_stop_and_transport_fail_before_query(self):
        game = StoryGame()
        self.assertFalse(self.run_sweep(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])
        game.cli._transport_err = "fixture"
        self.assertFalse(self.run_sweep(game).ok)
        self.assertEqual(game.calls, [])

    def test_mid_request_role_socket_stop_or_day_change_retains_unknown(self):
        for change in ("role", "socket", "client", "stop", "day"):
            game, stopped = StoryGame(), [False]
            def sent(command):
                if command != 13005:
                    return
                if change == "role":
                    game.bot.role["rid"] += 1000
                elif change == "socket":
                    game.cli.sock = object()
                elif change == "client":
                    game.bot.cli = SimpleNamespace(sock=object())
                elif change == "stop":
                    stopped[0] = True
                else:
                    game.timestamp += 86400
            game.on_send = sent
            result = self.run_sweep(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertTrue(result.replies[0]["unknownWrite"])
            self.assertEqual(self.commands(game).count(13005), 1)

    def test_busy_state_never_exits_or_sweeps(self):
        game = StoryGame()
        game.override = lambda command, reply: {"is_in_combat": 1} if command == 20030 else reply
        self.assertFalse(self.run_sweep(game).ok)
        self.assertNotIn(13005, self.commands(game))

    def test_registered_entry_delegates_and_returns_structured_result(self):
        game = StoryGame()
        with patch.object(TF, "make_r", return_value=game):
            result = TR.build_tasks()["sweep"].run(game.bot, {
                "log": lambda _: None, "params": {"sweep": {"dry_run": False}}})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)

    def test_pending_is_durable_before_send_and_remains_after_missing_ack(self):
        game = StoryGame()
        role = tuple(game.bot.role[key] for key in ("rid", "srv_id", "name"))
        seen = []
        game.on_send = lambda cmd: seen.append(S.read_receipt(role)["pending"]) if cmd == 13005 else None
        game.override = lambda cmd, reply: None if cmd == 13005 else reply
        result = self.run_sweep(game)
        self.assertFalse(result.ok)
        self.assertTrue(result.replies[0]["unknownWrite"])
        self.assertEqual(len(seen), 1)
        self.assertEqual(seen[0]["origin"], "reservedBeforeSend")
        self.assertEqual(S.read_receipt(role)["pending"], seen[0])
        self.assertFalse(S.receipt_path(role).with_suffix(".lock").exists())
        check = subprocess.run([sys.executable, "-X", "utf8", "-c",
            "import json,sys;from pathlib import Path;import story_sweep_runtime as s;"
            "s.RECEIPT_DIR=Path(sys.argv[1]);"
            "assert s.read_receipt(json.loads(sys.argv[2]))['pending']['dun_id']==10020",
            str(S.RECEIPT_DIR), json.dumps(role)], capture_output=True, timeout=15)
        self.assertEqual(check.returncode, 0, check.stderr.decode("utf-8"))

    def test_pending_blocks_new_session_even_on_next_day_but_allows_readonly_preview(self):
        game = StoryGame()
        game.override = lambda cmd, reply: None if cmd == 13005 else reply
        self.assertFalse(self.run_sweep(game).ok)
        replacement = StoryGame()
        replacement.bot.role = deepcopy(game.bot.role)
        replacement.timestamp += 86400
        result = self.run_sweep(replacement)
        self.assertFalse(result.ok)
        self.assertTrue(result.replies[0]["unknownWrite"])
        self.assertEqual(replacement.calls, [])
        preview = S.run_sweep(replacement)
        self.assertTrue(preview.ok)
        self.assertTrue(preview.skipped)
        self.assertTrue(preview.replies[0]["unknownWrite"])
        self.assertNotIn(13005, self.commands(replacement))

    def test_confirmed_or_explicitly_rejected_ack_clears_only_own_pending(self):
        for rejected in (False, True):
            game = StoryGame()
            if rejected:
                game.override = lambda cmd, reply: (
                    dict(reply, code=0, items=[]) if cmd == 13005 else reply)
            result = self.run_sweep(game)
            self.assertEqual(result.ok, not rejected)
            role = (game.bot.role["rid"], "fixture")
            self.assertIsNone(S.read_receipt(role)["pending"])

    def test_same_role_lock_prevents_execution_without_queries(self):
        game = StoryGame()
        role = (game.bot.role["rid"], "fixture")
        with S.receipt(role):
            result = self.run_sweep(game)
            self.assertFalse(result.ok)
            self.assertEqual(game.calls, [])
        self.assertFalse(S.receipt_path(role).with_suffix(".lock").exists())

    def test_corrupt_or_wrong_role_receipt_blocks_before_queries(self):
        for raw in ("{", "[]", json.dumps({"version": True, "role": [1, "fixture"], "pending": None}),
                    json.dumps({"version": 1, "role": [1, "other"], "pending": None}),
                    json.dumps({"version": 1, "role": [1, "fixture"], "pending": {}}),
                    " " * 65537):
            game = StoryGame()
            role = (game.bot.role["rid"], "fixture")
            path = S.receipt_path(role)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(raw, encoding="utf-8")
            self.assertFalse(self.run_sweep(game).ok)
            self.assertEqual(game.calls, [])
            self.assertFalse(path.with_suffix(".lock").exists())

    def test_pending_storage_failure_prevents_first_write(self):
        game = StoryGame()
        with patch.object(S.os, "fsync", side_effect=OSError("fixture")):
            result = self.run_sweep(game)
        self.assertFalse(result.ok)
        self.assertNotIn(13005, self.commands(game))

    def test_pending_clear_failure_does_not_claim_confirmation(self):
        game = StoryGame()
        native = S.os.fsync
        calls = []
        def sync(fd):
            calls.append(fd)
            if len(calls) == 2:
                raise OSError("fixture")
            native(fd)
        with patch.object(S.os, "fsync", side_effect=sync):
            result = self.run_sweep(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertTrue(result.replies[0]["unknownWrite"])
        self.assertIsNotNone(S.read_receipt((game.bot.role["rid"], "fixture"))["pending"])

    def test_changed_state_after_resource_reads_does_not_send_or_reserve(self):
        game = StoryGame()
        game.on_send = lambda cmd: game.quick.update(auto_num=1) if cmd == 20030 else None
        result = self.run_sweep(game)
        self.assertFalse(result.ok)
        self.assertNotIn(13005, self.commands(game))
        self.assertFalse(S.receipt_path((game.bot.role["rid"], "fixture")).exists())


class NativeStoryRulesTests(unittest.TestCase):
    def test_portable_native_rules_and_all_shipping_inventories(self):
        rules = S.load_rules()
        self.assertEqual((rules["free"], rules["daily"], rules["perStage"], rules["ticket"]), (3, 10, 5, 10003))
        self.assertEqual(len(rules["stages"]), 680)
        import build_exe as BE
        import build_release as BR
        self.assertIn("story_sweep_runtime", BE.HIDDEN)
        self.assertIn("story_sweep_runtime.py", BR.RUNTIME)
        self.assertIn("story_sweep_runtime.py", BR.SPLIT_CORE_SEEDS)


class StoryMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    connect_fixture = _Base.connect_fixture

    def test_actual_main_free_sweep_keeps_result_and_controls(self):
        game = StoryGame()
        game.bot, self.bot.cli = self.bot, game.cli
        self.connect_fixture()
        results = []
        self.window.task_batch_finished.connect(lambda mode, value: results.append(value))
        rules = StorySweepTests()
        rules.setUp()
        self.addCleanup(rules.doCleanups)
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["sweep"], action="run",
                params={"sweep": {"dry_run": False}}))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(results[0]["sweep"].ok)
        self.assertEqual(results[0]["sweep"].done, 1)
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())
        self.bot.close.assert_not_called()

    def test_actual_main_stop_before_write_keeps_cancelled_result_and_controls(self):
        game = StoryGame()
        game.bot, self.bot.cli = self.bot, game.cli
        self.connect_fixture()
        results = []
        self.window.task_batch_finished.connect(lambda mode, value: results.append(value))
        setup = StorySweepTests()
        setup.setUp()
        self.addCleanup(setup.doCleanups)
        game.on_send = lambda cmd: setattr(self.window.worker, "_stop", True) if cmd == 13000 else None
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["sweep"], action="run",
                params={"sweep": {"dry_run": False}}))
            self.spin(lambda: len(results) == 1)
        self.assertFalse(results[0]["sweep"].ok)
        self.assertEqual(results[0]["sweep"].done, 0)
        self.assertNotIn(13005, [code for code, _ in game.calls])
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())


if __name__ == "__main__":
    unittest.main()
