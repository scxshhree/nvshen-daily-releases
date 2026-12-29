"""Native helper groups, safe defaults, typed results and immediate completion."""

from copy import deepcopy
import json
from pathlib import Path
import socket
import struct
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import daily_rewards_runtime as R
import nvshen_bot as NB
import task_config as TC
import task_feature as TF
import task_runner as TR
from test_daily_gift import GiftSession


class HelperGame(GiftSession):
    def __init__(self):
        super().__init__()
        self.cli.codec = self.codec
        self.reply = {"results": [{"code": 1, "item_list": []} for _ in R.HELPER_GROUPS]}

    def send(self, command, values=None, **kwargs):
        self.calls.append((command, deepcopy(values)))
        body = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], body)
        assert decoded == values and used == len(body)
        self.on_send(command)
        if command != 10980:
            raise AssertionError("Helper must not issue extra mutations or queries")
        return deepcopy(self.reply)


class HelperTests(unittest.TestCase):
    def run_task(self, game, options=None, stop=None):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()["helper"].run(game.bot, {
                "params": {"helper": options}, "stop": stop, "log": lambda _: None})

    def test_native_thirteen_options_map_to_eleven_result_categories(self):
        game = HelperGame()
        game.reply["results"][1]["item_list"] = [{"item_bid": 1, "item_num": 100}]
        result = self.run_task(game, {"dj_1": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        args = game.calls[0][1]["args"]
        self.assertEqual([row["key"] for row in args], list(R.HELPER_KEYS))
        self.assertEqual([row for row in args if row["val"]], [{"key": "dj_1", "val": 1}])
        self.assertEqual(len(result.replies[0]["categories"]), 11)
        self.assertTrue(result.replies[0]["serverResultValidated"])
        self.assertEqual(len(game.calls), 1)
        reply_body = game.codec.enc_fields(game.codec.recv["10980"], game.reply)
        self.assertEqual(game.codec.decode(10980, reply_body), game.reply)

    def test_no_parameters_share_gui_defaults_without_paid_point_gold(self):
        for options in (None, {}):
            game = HelperGame()
            result = self.run_task(game, options)
            self.assertTrue(result.ok)
            values = {row["key"]: row["val"] for row in game.calls[0][1]["args"]}
            self.assertEqual(values, {key: int(value) for key, value in TC.defaults("helper").items()
                                      if key in R.HELPER_KEYS})
            self.assertEqual((values["dj_2"], values["dj_3"], values["guild_dun_sweep"]), (0, 0, 0))
        self.assertTrue(TR.build_tasks()["helper"].default)

    def test_explicit_saved_paid_switch_is_not_silently_replaced_by_new_default(self):
        game = HelperGame()
        self.assertTrue(self.run_task(game, {"dj_2": True}).ok)
        self.assertEqual([row for row in game.calls[0][1]["args"] if row["val"]],
                         [{"key": "dj_2", "val": 1}])

    def test_explicit_partial_options_leave_every_omitted_action_off(self):
        values, preview = R.helper_options({"tower_sweep": 2})
        self.assertFalse(preview)
        self.assertEqual([key for key, value in values.items() if value], ["tower_sweep"])

    def test_invalid_settings_fail_before_network(self):
        for options in ([], False, {"dj_1": "true"}, {"dj_1": 2},
                        {"tower_sweep": True}, {"tower_sweep": -1}, {"dungeon_sweep_3": 11},
                        {"guild_donate": 3}, {"dry_run": "false"}):
            game = HelperGame()
            self.assertFalse(self.run_task(game, options).ok)
            self.assertEqual(game.calls, [])

    def test_preview_and_all_off_never_send_even_a_zero_helper_request(self):
        for options in ({"dry_run": True}, {"dj_1": False}):
            game = HelperGame()
            result = self.run_task(game, options)
            self.assertTrue(result.ok)
            self.assertEqual(game.calls, [])
            self.assertEqual(result.skipped, options.get("dry_run", False))

    def test_complete_empty_results_are_idle_not_eleven_completed_actions(self):
        result = self.run_task(HelperGame(), {"dj_1": 1})
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)

    def test_selected_failure_preserves_other_reported_output_without_retry(self):
        game = HelperGame()
        game.reply["results"][0]["item_list"] = [{"item_bid": 31, "item_num": 10}]
        game.reply["results"][1]["code"] = 0
        result = self.run_task(game, {"fp_switch": 1, "dj_1": 1})
        self.assertFalse(result.ok)
        self.assertFalse(result.idle)
        self.assertEqual(result.done, 1)
        self.assertIn("金幣點金", result.detail)
        self.assertEqual(len(game.calls), 1)

    def test_disabled_failure_is_not_a_selected_failure_or_output(self):
        game = HelperGame()
        game.reply["results"][2]["code"] = 0
        self.assertTrue(self.run_task(game, {"dj_1": 1}).ok)

    def test_native_guild_code_two_is_failure_but_empty_source_box_is_idle(self):
        game = HelperGame()
        game.reply["results"][3]["code"] = 2
        result = self.run_task(game, {"guild_dun_sweep": 1})
        self.assertFalse(result.ok)
        self.assertIn("公會副本", result.detail)
        game = HelperGame()
        game.reply["results"][5]["code"] = 2
        result = self.run_task(game, {"egg_switch": 1})
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)

    def test_unknown_codes_missing_rows_and_extra_rows_are_not_success(self):
        for reply in (None, {}, {"results": []},
                      {"results": [{"code": 1, "item_list": []}] * 13},
                      {"results": [{"code": True, "item_list": []}] * 11},
                      {"results": [{"code": 3, "item_list": []}] * 11}):
            game = HelperGame()
            game.reply = reply
            self.assertFalse(self.run_task(game, {"dj_1": 1}).ok)
            self.assertEqual(len(game.calls), 1)

    def test_disabled_or_refused_output_and_zero_items_are_not_confirmed(self):
        for index, code, award in ((0, 1, {"item_bid": 31, "item_num": 1}),
                                    (1, 0, {"item_bid": 1, "item_num": 1}),
                                    (1, 1, {"item_bid": 0, "item_num": 1}),
                                    (1, 1, {"item_bid": 1, "item_num": 0})):
            game = HelperGame()
            game.reply["results"][index] = {"code": code, "item_list": [award]}
            self.assertFalse(self.run_task(game, {"dj_1": 1}).ok)

    def test_duplicate_award_ids_are_valid_native_stacks_not_lost_or_rejected(self):
        game = HelperGame()
        game.reply["results"][5]["item_list"] = [{"item_bid": 111003, "item_num": 1}] * 2
        self.assertTrue(self.run_task(game, {"egg_switch": 1}).ok)

    def test_cancellation_and_session_replacement_prevent_result_application(self):
        for mode in ("stop", "socket", "role", "client", "transport"):
            game = HelperGame()
            stopped = [False]
            def mutate(command):
                if mode == "stop":
                    stopped[0] = True
                elif mode == "socket":
                    game.cli.sock = object()
                elif mode == "role":
                    game.bot.role["rid"] += 1
                elif mode == "client":
                    game.bot.cli = object()
                else:
                    game.cli._transport_err = "fixture"
            game.on_send = mutate
            result = self.run_task(game, {"dj_1": 1}, lambda: stopped[0])
            self.assertFalse(result.ok, mode)
            self.assertEqual(len(game.calls), 1)

    def test_stop_before_execution_never_sends(self):
        game = HelperGame()
        self.assertFalse(self.run_task(game, {"dj_1": 1}, lambda: True).ok)
        self.assertEqual(game.calls, [])

    def test_send_exception_has_one_unknown_attempt_and_no_replay(self):
        game = HelperGame()
        game.on_send = lambda command: (_ for _ in ()).throw(OSError("fixture"))
        result = self.run_task(game, {"dj_1": 1})
        self.assertFalse(result.ok)
        self.assertEqual(len(game.calls), 1)
        self.assertIsNone(result.replies[1]["reply"])

    def test_transport_wait_stops_on_native_result_not_unrelated_notice(self):
        class Client:
            def send(self, *args):
                pass

            def pump(self, **kwargs):
                self.options = kwargs
                return [(12741, {"msg": "notice"}), (10980, {"results": []})]

        client = Client()
        self.assertEqual(TF._ask(client, 10980, {"args": []}), {"results": []})
        self.assertTrue(client.options["until"](10980))
        self.assertFalse(client.options["until"](12741))

    def test_registered_real_socket_uses_new_result_not_cached_output_and_keeps_pushes(self):
        game = HelperGame()
        client = NB.GameClient(game.codec, "fixture", 0)
        local, remote = socket.socketpair()
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        stale = deepcopy(game.reply)
        stale["results"][1]["item_list"] = [{"item_bid": 1, "item_num": 100}]
        client.frames = [(10980, stale)]
        original, calls = client.send, []

        def send(command, values=None, **options):
            original(command, values, **options)
            calls.append((command, values))
            frames = []
            for code, value in ((12741, {"msg": "before"}), (10980, game.reply),
                                (12741, {"msg": "after"})):
                body = game.codec.enc_fields(game.codec.recv[str(code)], value)
                frames.append(struct.pack(">IH", len(body) + 2, code) + body)
            remote.sendall(b"".join(frames))

        bot = SimpleNamespace(cli=client, role={"rid": 1, "srv_id": "fixture", "name": "Main"})
        with patch.object(client, "send", side_effect=send), patch.object(TF.RShim, "MIN_GAP", 0):
            result = TR.build_tasks()["helper"].run(bot, {
                "params": {"helper": {"dj_1": 1}}, "log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(calls), 1)
        self.assertEqual([client.codec.decode(code, value)["msg"]
                          for code, value in client.frames if code == 12741],
                         ["before", "after"])


class HelperGuardTests(unittest.TestCase):
    def setUp(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        import run_helper_gui_session as driver
        self.driver = driver
        self.game = HelperGame()
        self.guard = driver.FreeHelperGuard()
        self.guard.arm(self.game.cli)
        self.body = self.game.codec.enc_fields(self.game.codec.send["10980"], {
            "args": [{"key": key, "val": value} for key, value in driver.free_options().items()]})

    def test_exact_free_request_once_only(self):
        self.guard.check(self.game.cli, self.body)
        with self.assertRaises(PermissionError):
            self.guard.check(self.game.cli, self.body)

    def test_paid_extra_bytes_wrong_socket_and_other_actions_rejected(self):
        options = self.driver.free_options()
        options["dj_2"] = 1
        paid = self.game.codec.enc_fields(self.game.codec.send["10980"], {
            "args": [{"key": key, "val": value} for key, value in options.items()]})
        for body in (paid, self.body + b"\0", b"\0\0"):
            with self.assertRaises(PermissionError):
                self.guard.check(self.game.cli, body)
        self.game.cli.sock = object()
        with self.assertRaises(PermissionError):
            self.guard.check(self.game.cli, self.body)

    def test_captured_baseline_codec_and_independent_empty_free_counter(self):
        path = Path(__file__).resolve().parents[1] / "reports/python-helper-main14-baseline-20261028.json"
        receipt = json.loads(path.read_text(encoding="utf-8"))
        reply = receipt["phase"]["verification"][0]["reply"]
        self.assertEqual(self.driver.confirm_free_point(
            self.game.codec, receipt["pointBefore"], receipt["pointAfter"], reply)["pointUses"], 0)
        body = self.game.codec.enc_fields(self.game.codec.recv["10980"], reply)
        self.assertEqual(self.game.codec.decode(10980, body), reply)
        self.assertGreater(receipt["helperTaskSeconds"], 25)

    def test_independent_counter_requires_exact_free_gain_and_other_tiers_unchanged(self):
        path = Path(__file__).resolve().parents[1] / "reports/python-helper-main14-baseline-20261028.json"
        receipt = json.loads(path.read_text(encoding="utf-8"))
        before = deepcopy(receipt["pointBefore"])
        next(row for row in before["list"] if row["id"] == 1)["num"] = 0
        after = deepcopy(before)
        next(row for row in after["list"] if row["id"] == 1)["num"] = 1
        gain = next(row for row in before["list"] if row["id"] == 1)["gain"]
        reply = deepcopy(receipt["phase"]["verification"][0]["reply"])
        reply["results"][1]["item_list"] = [{"item_bid": 1, "item_num": gain}]
        self.assertEqual(self.driver.confirm_free_point(
            self.game.codec, before, after, reply)["pointUses"], 1)
        reply["results"][1]["item_list"][0]["item_num"] += 1
        with self.assertRaises(ValueError):
            self.driver.confirm_free_point(self.game.codec, before, after, reply)


class HelperMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_normal_registered_worker_finishes_and_restores_controls(self):
        game = HelperGame()
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        results = []
        selection = self.window.checked_keys()
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        options = deepcopy(self.window.params)
        options["helper"] = {"dj_1": 1}
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["helper"], action="run", params=options))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(results[0]["helper"].idle)
        self.assertEqual(len(game.calls), 1)
        self.assertEqual(self.window.checked_keys(), selection)
        self.assertTrue(self.window.btn_start.isEnabled())
        self.assertFalse(self.window.worker.isRunning())
        self.bot.close.assert_not_called()


if __name__ == "__main__":
    unittest.main()
