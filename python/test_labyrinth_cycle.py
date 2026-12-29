"""Completed labyrinth cycles never reopen teams; claims require fresh status."""

from copy import deepcopy
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

import auto_play as A
import daily_plus as D
import task_feature as T
import task_runner as TR
from test_auto_play_stop import EngineFixture


class CycleTests(unittest.TestCase):
    def game(self):
        game = EngineFixture()
        game.responses[A.C_LA_INFO]["is_all_finish"] = 1
        game.responses[A.C_LA_INFO].update(id=100, current_id=100)
        for room in game.responses[20602]['room_list']:
            room['status'] = 3
        game.responses[A.C_LA_BOXTASK] = {
            "kill_mon": 0, "list": [{"id": bid, "status": 0} for bid in A.LA_CHEST_THRESHOLDS]}
        return game

    def run_game(self, game, dry=False):
        return A.la_run(game.reader, dry=dry, stop=lambda: game.stopped, log=lambda _: None)

    def test_complete_zero_pass_count_does_not_pick_or_walk(self):
        for count in (0, 8, 21):
            game = self.game()
            game.responses[A.C_LA_INFO]["pass_num"] = count
            result = self.run_game(game)
            self.assertTrue(result["ok"], result["msg"])
            self.assertTrue(result["idle"])
            self.assertEqual(result["rooms"], 0)
            self.assertEqual(game.commands, [20600, 20604, 20602, 20634])

    def test_preview_reads_only_complete_base_and_never_claims(self):
        game = self.game()
        game.responses[A.C_LA_BOXTASK]["list"][0]["status"] = 1
        result = self.run_game(game, dry=True)
        self.assertTrue(result["ok"])
        self.assertTrue(result["preview"])
        self.assertEqual(game.commands, [20600, 20604])

    def test_missing_partial_boolean_trailing_base_never_selects_a_team(self):
        for reply in (None, {}, {"id": 1}, {"is_all_finish": 1}):
            game = self.game()
            game.responses[20600] = reply
            self.assertFalse(self.run_game(game)["ok"])
            self.assertEqual(game.commands, [20600])
        for field, value in (("pass_num", True), ("is_all_finish", 2),
                             ("end_time", -1), ("_trailing", 1)):
            game = self.game()
            game.responses[20600][field] = value
            self.assertFalse(self.run_game(game)["ok"])
            self.assertEqual(game.commands, [20600])

    def test_inactive_or_expired_cycle_does_not_claim_or_pick(self):
        for state in ("future", "past"):
            game = self.game()
            now = game.client.now()
            game.responses[20600].update(
                start_time=now + 100 if state == "future" else now - 200,
                end_time=now + 200 if state == "future" else now - 100)
            result = self.run_game(game)
            self.assertTrue(result["ok"], result["msg"])
            self.assertTrue(result["idle"])
            self.assertEqual(game.commands, [20600])

    @unittest.skipUnless((Path(__file__).resolve().parents[1] / "tools/export_activity_reward_data.py").is_file(), "需要原始开发工作区：tools/export_activity_reward_data.py")
    def test_native_five_thresholds_and_no_zero_bulk_claim_id(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_activity_reward_data import table
        rows = table(Path(__file__).resolve().parents[1] / "src_lua/config/adventure_data.lua",
                     "Config.AdventureData.data_round_reward_list")
        self.assertEqual(A.LA_CHEST_THRESHOLDS, {key: row["count"] for key, row in rows.items()})
        game = self.game()
        game.responses[20634] = {"kill_mon": 30, "list": [
            {"id": bid, "status": 1} for bid in A.LA_CHEST_THRESHOLDS]}
        result = self.run_game(game)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["claimed"], [1, 2, 3, 4, 5])
        self.assertEqual([values["id"] for cmd, values in game.calls if cmd == 20635], [1, 2, 3, 4, 5])
        self.assertFalse({20605, 20608, 20620} & set(game.commands))

    def test_unknown_claim_ack_never_replays_or_moves_to_later_tier(self):
        for ack in (None, {}, {"code": 2, "msg": ""}, {"code": True, "msg": ""}):
            game = self.game()
            game.responses[20634] = {"kill_mon": 10, "list": [
                {"id": bid, "status": int(bid <= 2)} for bid in A.LA_CHEST_THRESHOLDS]}
            game.responses[20635] = ack
            result = self.run_game(game)
            self.assertFalse(result["ok"])
            self.assertEqual(result.get("claimed"), [])
            self.assertEqual(game.commands.count(20635), 1)

    def test_ack_without_independent_status_change_cannot_count_claim(self):
        game = self.game()
        game.responses[20634]["kill_mon"] = 5
        game.responses[20634]["list"][0]["status"] = 1
        send = game.reader.send
        def no_update(command, values, **options):
            if command == 20635:
                game.calls.append((command, deepcopy(values)))
                return {"code": 1, "msg": ""}
            return send(command, values, **options)
        game.reader.send = no_update
        result = self.run_game(game)
        self.assertFalse(result["ok"])
        self.assertEqual(result["claimed"], [])
        self.assertEqual(game.commands.count(20635), 1)

    def test_partial_claim_preserved_after_second_ack_unknown(self):
        game = self.game()
        game.responses[20634] = {"kill_mon": 10, "list": [
            {"id": bid, "status": int(bid <= 2)} for bid in A.LA_CHEST_THRESHOLDS]}
        send = game.reader.send
        def fail_second(command, values, **options):
            reply = send(command, values, **options)
            return None if command == 20635 and values["id"] == 2 else reply
        game.reader.send = fail_second
        result = self.run_game(game)
        self.assertFalse(result["ok"])
        self.assertEqual(result["claimed"], [1])
        self.assertEqual(game.commands.count(20635), 2)

    def test_duplicate_unknown_incomplete_or_unearned_chest_is_failure(self):
        for boxes in (
            {"list": [], "kill_mon": 0},
            {"list": [{"id": 1, "status": 1}], "kill_mon": 0},
            {"list": [{"id": 1, "status": 0}] * 5, "kill_mon": 5},
            {"list": [{"id": 0, "status": 0}], "kill_mon": 0},
            None):
            game = self.game()
            game.responses[20634] = boxes
            result = self.run_game(game)
            self.assertFalse(result["ok"])
            self.assertNotIn(20635, game.commands)

    def test_claiming_cannot_hide_same_cycle_progress_or_eligibility_change(self):
        for kind in ("cycle", "kill", "chest", "progress"):
            game = self.game()
            game.responses[20634]["kill_mon"] = 5
            game.responses[20634]["list"][0]["status"] = 1
            reads = [0]
            def change(command, values):
                if command == 20634:
                    reads[0] += 1
                    if reads[0] == 1:
                        if kind == "cycle":
                            game.responses[20600]["start_time"] += 1
                        elif kind == "progress":
                            game.responses[20600]["pass_num"] += 1
                        elif kind == "kill":
                            game.responses[20634]["kill_mon"] = 6
                if command == 20635 and kind == "chest":
                    game.responses[20634]["list"][1]["status"] = 2
            game.on_send = change
            result = self.run_game(game)
            # A changing kill counter before the first observed snapshot is valid.
            if kind == "kill":
                self.assertTrue(result["ok"], result["msg"])
            else:
                self.assertFalse(result["ok"], result["msg"])

    def test_pre_stop_and_stop_after_base_never_select_or_claim(self):
        game = self.game()
        game.stop()
        result = self.run_game(game)
        self.assertEqual(result["halted"], "cancelled")
        self.assertEqual(game.commands, [])
        game = self.game()
        game.on_send = lambda command, values: game.stop()
        result = self.run_game(game)
        self.assertEqual(result["halted"], "cancelled")
        self.assertEqual(game.commands, [20600])

    def test_day_transport_and_identity_change_stop_before_chests(self):
        from types import SimpleNamespace
        for kind in ("day", "transport", "role"):
            game = self.game()
            game.reader.bot = SimpleNamespace(cli=game.client, role={"rid": 1, "srv_id": "own"})
            now = game.client.now()
            def change(command, values):
                if kind == "day":
                    game.client.now = lambda: now + 86400
                elif kind == "transport":
                    game.client._transport_err = "fixture"
                else:
                    game.reader.bot.role["rid"] = 2
            game.on_send = change
            result = self.run_game(game)
            self.assertFalse(result["ok"])
            self.assertEqual(game.commands, [20600])

    def test_registered_result_counts_confirmed_chests_not_room_attempts(self):
        game = self.game()
        game.responses[20634]["kill_mon"] = 5
        game.responses[20634]["list"][0]["status"] = 1
        with patch.object(T, "make_r", return_value=game.reader):
            result = A._mk_labyrinth3().run(object(), {"log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertFalse(result.idle)
        self.assertEqual(result.replies[0]["modeResult"]["rooms"], 0)

    def test_plus_complete_cycle_still_delegates_reward_check(self):
        game = self.game()
        from task_registry import TaskResult
        expected = TaskResult(True, 0, "no rewards", idle=True)
        with patch.object(T, "make_r", return_value=game.reader), \
                patch.object(TR.Runner, "run_task", return_value=expected) as run:
            result = D.run_plus(object(), ctx={"params": {"actchain": {"claim_festival": False}}},
                                only=["labyrinth"], log=lambda _: None)
        self.assertTrue(result["ok"])
        self.assertIs(result["results"]["labyrinth"], expected)
        run.assert_called_once()

    def test_registered_partial_claim_failure_preserves_only_confirmed_done(self):
        game = self.game()
        game.responses[20634] = {"kill_mon": 10, "list": [
            {"id": bid, "status": int(bid <= 2)} for bid in A.LA_CHEST_THRESHOLDS]}
        send = game.reader.send
        def fail(command, values, **options):
            reply = send(command, values, **options)
            return None if command == 20635 and values["id"] == 2 else reply
        game.reader.send = fail
        with patch.object(T, "make_r", return_value=game.reader):
            result = A._mk_labyrinth3().run(object(), {"log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)


class CycleGuiTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def fixture(self):
        game = CycleTests().game()
        game.reader.bot = self.bot
        self.bot.cli = game.client
        self.connect_fixture()
        return game

    def test_actual_main_completed_cycle_is_idle_not_new_exploration(self):
        game = self.fixture()
        saved, selected, results = deepcopy(self.window.params), self.window.checked_keys(), []
        self.window.task_batch_finished.connect(lambda mode, rows: results.append(rows))
        options = deepcopy(saved)
        options["labyrinth"] = {"dry_run": False}
        with patch.object(T, "make_r", return_value=game.reader):
            self.assertTrue(self.window._start_worker(["labyrinth"], action="run", params=options))
            self.spin(lambda: bool(results))
        result = results[0]["labyrinth"]
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual(game.commands, [20600, 20604, 20602, 20634])
        self.assertEqual(self.window.params, saved)
        self.assertEqual(self.window.checked_keys(), selected)
        self.assertFalse(self.window.worker.isRunning())

    def test_actual_main_stop_after_base_prevents_chests_and_room_operations(self):
        game = self.fixture()
        results = []
        self.window.task_batch_finished.connect(lambda mode, rows: results.append(rows))
        game.on_send = lambda command, values: self.window.worker.stop()
        with patch.object(T, "make_r", return_value=game.reader):
            self.assertTrue(self.window._start_worker(
                ["labyrinth"], action="run", params={"labyrinth": {"dry_run": False}}))
            self.spin(lambda: bool(results))
        self.assertFalse(results[0]["labyrinth"].ok)
        self.assertEqual(game.commands, [20600])
        self.assertFalse(self.window.worker.isRunning())


if __name__ == "__main__":
    unittest.main()
