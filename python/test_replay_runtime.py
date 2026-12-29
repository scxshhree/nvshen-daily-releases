"""Native replay requests, free daily limits and independent confirmations."""

from copy import deepcopy
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import replay_runtime as R
import task_feature as TF
import task_runner as TR
from test_daily_gift import GiftSession
from test_shop_queries import shop_fixture


class ReplayGame(GiftSession):
    def __init__(self, used=0, rows=6):
        super().__init__()
        self.cli.codec = self.codec
        self.timestamp = 1793116800
        self.cli.now = lambda: self.timestamp
        self.used = used
        self.rows = []
        for index in range(rows):
            row = shop_fixture(self.codec.recv["19902"][-1]["fields"])
            row.update(id=100 + index, combat_type=2, a_srv_id="fixture", b_srv_id="fixture")
            self.rows.append(row)
        self.collection = {}
        self.override = lambda command, values, reply: reply

    def send(self, command, values=None, **options):
        values = dict(values or {})
        self.calls.append((command, values))
        fields = self.codec.send[str(command)]
        body = self.codec.enc_fields(fields, values)
        decoded, used = self.codec.dec_fields(fields, body)
        assert decoded == values and used == len(body), "Request does not match native fields"
        self.on_send(command)
        if command == 19906:
            reply = {"like": self.used}
        elif command == 19902:
            start, size = values["start"], values["num"]
            reply = dict(values, len=len(self.rows),
                         replay_list=deepcopy(self.rows[start - 1:start - 1 + size]))
        elif command in (19903, 19904):
            row = next(row for row in self.rows if R.identity(row) == (
                values["id"], values["srv_id"], values["combat_type"]))
            if self.update:
                if command == 19903:
                    self.used += 1
                    row["flag"] = 1
                else:
                    row["is_collect"] = 1
                    self.collection[R.identity(row)] = deepcopy(row)
            reply = {"code": 1, "msg": "", "id": row["id"]}
            if command == 19904:
                reply["type"] = values["type"]
        elif command == 19901:
            reply = {"type": 99, "replay_list": list(deepcopy(self.collection).values())}
        else:
            raise AssertionError("Unexpected gameplay or playback command")
        return deepcopy(self.override(command, values, reply))


class ReplayTests(unittest.TestCase):
    def run_replay(self, game, params=None, stop=None):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()["vediolike"].run(game.bot, {
                "params": {"vediolike": params}, "stop": stop, "log": lambda _: None})

    def codes(self, game):
        return [cmd for cmd, _ in game.calls]

    def test_native_fields_three_likes_and_fresh_counter_confirm_each_action(self):
        game = ReplayGame()
        result = self.run_replay(game, {"max_like": 5})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual(game.used, 3)
        self.assertEqual([vals for cmd, vals in game.calls if cmd == 19903], [
            {"id": 100 + i, "srv_id": "fixture", "combat_type": 2} for i in range(3)])
        self.assertEqual(self.codes(game).count(19906), 4)
        for record in result.replies[1:]:
            fields = game.codec.recv[str(record["cmd"])]
            body = game.codec.enc_fields(fields, record["reply"])
            self.assertEqual(game.codec.decode(record["cmd"], body), record["reply"])
        game.calls.clear()
        rerun = self.run_replay(game)
        self.assertTrue(rerun.idle)
        self.assertEqual(game.calls, [(19906, {})])

    def test_partial_daily_use_only_spends_remaining_free_like(self):
        game = ReplayGame(2)
        result = self.run_replay(game, {"max_like": 20})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.used, 3)

    def test_only_current_unliked_rows_are_submitted(self):
        game = ReplayGame()
        game.rows[0]["flag"] = 1
        result = self.run_replay(game, {"max_like": 1})
        self.assertTrue(result.ok)
        self.assertEqual(next(vals["id"] for cmd, vals in game.calls if cmd == 19903), 101)

    def test_liked_first_page_can_continue_to_actual_next_page(self):
        game = ReplayGame(rows=33)
        for row in game.rows[:30]:
            row["flag"] = 1
        result = self.run_replay(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual([vals["start"] for cmd, vals in game.calls if cmd == 19902], [1, 31])

    def test_unchecked_remaining_pages_at_bound_are_not_reported_as_complete(self):
        game = ReplayGame(rows=91)
        for row in game.rows:
            row["flag"] = 1
        result = self.run_replay(game)
        self.assertFalse(result.ok)
        self.assertEqual(self.codes(game).count(19902), 3)
        self.assertNotIn(19903, self.codes(game))

    def test_preview_zero_budget_and_both_disabled_never_mutate(self):
        for params in ({"dry_run": True}, {"max_like": 0}, {"like": False, "collect": False}):
            game = ReplayGame()
            result = self.run_replay(game, params)
            self.assertTrue(result.ok, result.detail)
            self.assertNotIn(19903, self.codes(game))
            self.assertNotIn(19904, self.codes(game))

    def test_bad_switches_or_limit_never_send(self):
        for params in (False, [], {"like": 1}, {"collect": "false"}, {"dry_run": 0},
                       {"max_like": True}, {"max_like": -1}, {"max_like": 21},
                       {"max_like": "3"}):
            game = ReplayGame()
            self.assertFalse(self.run_replay(game, params).ok)
            self.assertEqual(game.calls, [])

    def test_bad_daily_count_never_reads_hall_or_sends_likes(self):
        for reply in (None, {}, {"like": True}, {"like": 4}, {"like": -1},
                      {"like": 0, "_trailing": 0}):
            game = ReplayGame()
            game.override = lambda *args: reply
            self.assertFalse(self.run_replay(game).ok)
            self.assertEqual(self.codes(game), [19906])

    def test_empty_hall_is_idle_but_missing_hall_is_not(self):
        game = ReplayGame(rows=0)
        self.assertTrue(self.run_replay(game).idle)
        game.override = lambda cmd, vals, reply: None if cmd == 19902 else reply
        self.assertFalse(self.run_replay(game).ok)

    def test_hall_metadata_or_duplicate_identity_prevents_all_writes(self):
        for change in ({"type": 2}, {"cond_type": 1}, {"start": 2}, {"num": 10},
                       {"len": 0}, {"_dec_err": "fixture"}):
            game = ReplayGame()
            game.override = lambda cmd, vals, reply: (
                dict(reply, **change) if cmd == 19902 else reply)
            self.assertFalse(self.run_replay(game).ok)
            self.assertNotIn(19903, self.codes(game))
        game = ReplayGame()
        game.rows[1] = deepcopy(game.rows[0])
        self.assertFalse(self.run_replay(game).ok)
        self.assertNotIn(19903, self.codes(game))

    def test_bad_row_fields_signed_flags_and_nested_fields_prevent_all_writes(self):
        for change in ({"id": 0}, {"a_srv_id": ""}, {"combat_type": 0},
                       {"flag": True}, {"flag": -1}, {"is_collect": -1},
                       {"ext": [{"key": 1}]}, {"a_plist": [{"id": 2}]}):
            game = ReplayGame()
            game.rows[0].update(change)
            self.assertFalse(self.run_replay(game).ok)
            self.assertNotIn(19903, self.codes(game))

    def test_refused_wrong_identity_or_corrupt_ack_never_retries(self):
        for ack in (None, {}, {"code": 0, "msg": "", "id": 100},
                    {"code": True, "msg": "", "id": 100},
                    {"code": 1, "msg": "", "id": 101}):
            game = ReplayGame()
            game.override = lambda cmd, vals, reply: ack if cmd == 19903 else reply
            result = self.run_replay(game)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.codes(game).count(19903), 1)

    def test_accepted_without_exact_counter_increment_is_not_confirmed(self):
        for value in (0, 2, True):
            game = ReplayGame()
            game.override = lambda cmd, vals, reply: (
                {"like": value} if cmd == 19906 and 19903 in self.codes(game) else reply)
            result = self.run_replay(game)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.codes(game).count(19903), 1)

    def test_partial_confirmation_is_retained_before_second_unknown_write(self):
        game = ReplayGame()
        game.override = lambda cmd, vals, reply: (
            None if cmd == 19903 and vals["id"] == 101 else reply)
        result = self.run_replay(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.codes(game).count(19903), 2)
        self.assertEqual(sum(row.get("confirmed", False) for row in result.replies), 1)

    def test_send_failure_retains_attempt_without_retry(self):
        game = ReplayGame()
        def sent(command):
            if command == 19903:
                raise OSError("fixture")
        game.on_send = sent
        result = self.run_replay(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(result.replies[-1]["cmd"], 19903)
        self.assertIsNone(result.replies[-1]["reply"])
        self.assertEqual(self.codes(game).count(19903), 1)

    def test_actual_gui_capture_roundtrips_complete_schema_and_runs_same_engine(self):
        import json
        path = Path(__file__).resolve().parents[1] / "reports/python-replay-main14-20261028.json"
        report = json.loads(path.read_text(encoding="utf-8"))
        self.assertTrue(report["passed"])
        records = report["phases"][0]["verification"]
        self.assertEqual(records[0]["likes"], 3)
        game = ReplayGame(rows=0)
        for record in records[1:]:
            fields = game.codec.recv[str(record["cmd"])]
            body = game.codec.enc_fields(fields, record["reply"])
            self.assertEqual(game.codec.decode(record["cmd"], body), record["reply"])
        game.used = records[0]["dailyBefore"]
        game.rows = deepcopy(next(row["reply"]["replay_list"] for row in records
                                  if row.get("cmd") == 19902))
        result = self.run_replay(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual([vals for cmd, vals in game.calls if cmd == 19903],
                         [row["vals"] for row in records if row.get("cmd") == 19903])

    def test_cross_champion_uses_native_ext_server_route_not_a_server(self):
        game = ReplayGame(rows=1)
        game.rows[0].update(combat_type=31,
                            ext=[{"key": 1, "val": 0, "str": "route-server", "ext_list": []}])
        result = self.run_replay(game, {"max_like": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(next(vals["srv_id"] for cmd, vals in game.calls if cmd == 19903),
                         "route-server")

    def test_collection_explicit_add_requires_ack_and_fresh_list_and_rerun_is_idle(self):
        game = ReplayGame()
        params = {"like": False, "collect": True}
        result = self.run_replay(game, params)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["collections"], 1)
        self.assertEqual(next(vals for cmd, vals in game.calls if cmd == 19904),
                         {"id": 100, "type": 1, "srv_id": "fixture", "combat_type": 2})
        self.assertEqual(self.codes(game).count(19901), 2)
        self.assertTrue(self.run_replay(game, params).idle)
        self.assertEqual(self.codes(game).count(19904), 1)

    def test_collection_no_state_change_or_wrong_ack_is_not_confirmed(self):
        for change in ("no-change", "wrong-ack"):
            game = ReplayGame()
            if change == "no-change":
                game.update = False
            else:
                game.override = lambda cmd, vals, reply: (
                    dict(reply, type=0) if cmd == 19904 else reply)
            result = self.run_replay(game, {"like": False, "collect": True})
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.codes(game).count(19904), 1)

    def test_collection_never_removes_existing_entries(self):
        game = ReplayGame(rows=31)
        for row in game.rows[1:]:
            row = dict(row, is_collect=1)
            game.collection[R.identity(row)] = row
        result = self.run_replay(game, {"like": False, "collect": True})
        self.assertFalse(result.ok)
        self.assertNotIn(19904, self.codes(game))
        self.assertEqual(len(game.collection), 30)

    def test_prestop_and_transport_error_do_not_query(self):
        game = ReplayGame()
        self.assertFalse(self.run_replay(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])
        game.cli._transport_err = "fixture"
        self.assertFalse(self.run_replay(game).ok)
        self.assertEqual(game.calls, [])

    def test_role_socket_client_stop_or_midnight_change_cannot_confirm_write(self):
        for change in ("role", "socket", "client", "stop", "midnight"):
            game, stopped = ReplayGame(), [False]
            def sent(command):
                if command != 19903:
                    return
                if change == "role":
                    game.bot.role["rid"] = 2
                elif change == "socket":
                    game.cli.sock = object()
                elif change == "client":
                    game.bot.cli = SimpleNamespace(sock=object())
                elif change == "stop":
                    stopped[0] = True
                else:
                    game.timestamp += 86400
            game.on_send = sent
            result = self.run_replay(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.codes(game).count(19903), 1)

    def test_native_rules_and_both_packaging_manifests_include_runtime(self):
        import sys
        root = Path(__file__).resolve().parents[1]
        sys.path.insert(0, str(root / "tools"))
        from export_activity_reward_data import table
        rules = table(root / "src_lua/config/video_data.lua", "Config.VideoData.data_const")
        self.assertEqual(rules["likes_limit"]["val"], R.DAILY_LIKES)
        self.assertEqual(rules["self_collection_limit"]["val"], R.COLLECTION_LIMIT)
        import build_exe
        import build_release
        self.assertIn("replay_runtime", build_exe.HIDDEN)
        self.assertIn("replay_runtime.py", build_release.RUNTIME)


class ReplayGuardTests(unittest.TestCase):
    def setUp(self):
        import sys
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from run_login_rewards_session import ReplayLikeGuard
        self.guard_class = ReplayLikeGuard
        self.game = ReplayGame()
        self.client = self.game.cli
        self.client.frames = [
            (19906, {"like": 0}),
            (19902, {"type": 1, "cond_type": 0, "start": 1, "num": 30,
                     "len": 6, "replay_list": deepcopy(self.game.rows)})]
        self.values = {"id": 100, "srv_id": "fixture", "combat_type": 2}

    def body(self, values=None):
        return self.game.codec.enc_fields(self.game.codec.send["19903"], values or self.values)

    def test_only_fresh_unliked_target_and_original_fields_are_reserved_once(self):
        guard = self.guard_class(True, 3)
        guard.check(self.client, 19903, self.body())
        self.assertEqual(guard.sent, {(19903, 100, "fixture", 2)})
        self.client.frames.append((19906, {"like": 1}))
        with self.assertRaises(PermissionError):
            guard.check(self.client, 19903, self.body())

    def test_preview_collection_sharing_and_playback_are_refused(self):
        for execute, command in ((False, 19903), (True, 19904), (True, 19905), (True, 20018)):
            guard = self.guard_class(execute, 3)
            with self.assertRaises(PermissionError):
                guard.check(self.client, command, self.body())
            self.assertEqual(guard.sent, set())

    def test_unknown_target_wrong_server_and_extra_bytes_do_not_reserve(self):
        guard = self.guard_class(True, 3)
        for body in (self.body(dict(self.values, id=999)),
                     self.body(dict(self.values, srv_id="other")), self.body() + b"\0"):
            with self.assertRaises(PermissionError):
                guard.check(self.client, 19903, body)
        self.assertEqual(guard.sent, set())

    def test_latest_bad_counter_or_full_daily_quota_never_uses_old_counter(self):
        for reply in (None, {"like": True}, {"like": 3}, {"like": 0, "_trailing": 0}):
            self.client.frames = self.client.frames[:2] + [(19906, reply)]
            guard = self.guard_class(True, 3)
            with self.assertRaises((PermissionError, ValueError)):
                guard.check(self.client, 19903, self.body())
            self.assertEqual(guard.sent, set())

    def test_counter_socket_or_day_change_blocks_later_target(self):
        for change in ("counter", "socket", "day"):
            self.setUp()
            guard = self.guard_class(True, 3)
            guard.check(self.client, 19903, self.body())
            self.client.frames.append((19906, {"like": 0 if change == "counter" else 1}))
            if change == "socket":
                self.client.sock = object()
            elif change == "day":
                self.game.timestamp += 86400
            with self.assertRaises(PermissionError):
                guard.check(self.client, 19903, self.body(dict(self.values, id=101)))
            self.assertEqual(len(guard.sent), 1)


class ReplayMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_actual_main_completes_three_likes_and_repeated_run_is_query_only(self):
        game = ReplayGame()
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        selection = self.window.checked_keys()
        results = []
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["vediolike"], action="run"))
            self.spin(lambda: len(results) == 1)
            self.assertEqual(results[0]["vediolike"].done, 3)
            self.assertTrue(self.window._start_worker(["vediolike"], action="run"))
            self.spin(lambda: len(results) == 2)
        self.assertTrue(results[1]["vediolike"].idle)
        self.assertEqual(sum(cmd == 19903 for cmd, _ in game.calls), 3)
        self.assertEqual(self.window.checked_keys(), selection)
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())
        self.bot.close.assert_not_called()


if __name__ == "__main__":
    unittest.main()
