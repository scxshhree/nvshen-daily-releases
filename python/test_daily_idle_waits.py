"""Bounded complete state replies and exhausted free attempts need no extra waits."""

from copy import deepcopy
import json
from pathlib import Path
import socket
import struct
from types import SimpleNamespace
import threading
import time
import unittest
from unittest.mock import Mock, patch

import guildboss_runtime as G
import nvshen_bot as NB
import task_feature as TF
import task_runner as TR
from test_daily_reward_tail import TailSession
from test_guildboss_runtime import GuildSession
import test_main_daily_entry as MAIN

QUERIES = (24952, 25219, 29620)


def native_states():
    root = Path(__file__).resolve().parents[1]
    report = json.loads((root / "reports/python-full-daily-main12-profile-20261030.json").read_text(encoding="utf-8"))
    row = next(row for row in report["roles"] if row["role"] == "\u7231\u5764\u672c\u5764")
    return row["independentPasses"]["passes"]


class PassReadWaitTests(unittest.TestCase):
    def setUp(self):
        self.states = native_states()
        self.codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))

    def test_three_complete_native_state_replies_finish_on_the_first_matching_pump(self):
        for command in QUERIES:
            clock, calls = [0.0], []
            state = self.states[str(command)]
            def pump(**options):
                calls.append(options)
                clock[0] += .25
                return [(command, deepcopy(state))] if len(calls) == 1 else []
            client = SimpleNamespace(sock=object(), rx=b"", frames=[], send=Mock(), pump=pump)
            with self.subTest(command=command), patch.object(TF.time, "time", side_effect=lambda: clock[0]):
                value = TF._ask(client, command, {}, secs=2)
            self.assertEqual(value, state)
            self.assertEqual(len(calls), 1)
            self.assertTrue(calls[0]["until"](command))

    def test_unrelated_pushes_do_not_end_the_state_query_or_discard_coalesced_frames(self):
        for command in QUERIES:
            notice = (1199, {"time": 100})
            clock, calls = [0.0], []
            state = self.states[str(command)]
            def pump(**options):
                calls.append(options)
                clock[0] += .25
                return ([notice] if len(calls) == 1 else
                        [(command, deepcopy(state)), (12741, {"msg": "fixture"})] if len(calls) == 2 else [])
            client = SimpleNamespace(sock=object(), rx=b"", frames=[], send=Mock(), pump=pump)
            with self.subTest(command=command), patch.object(TF.time, "time", side_effect=lambda: clock[0]):
                self.assertEqual(TF._ask(client, command, {}, secs=2), state)
                self.assertEqual(len(calls), 2)
                self.assertEqual([code for code, _ in TF.last_frames()], [1199, command, 12741])

    def test_missing_current_reply_never_reuses_a_historical_state(self):
        for command in QUERIES:
            client = SimpleNamespace(sock=object(), rx=b"", frames=[(command, self.states[str(command)])],
                                     send=Mock(), pump=Mock(side_effect=ConnectionResetError("fixture")))
            with self.subTest(command=command):
                self.assertIsNone(TF._ask(client, command, {}, secs=1))
                self.assertEqual(list(TF.last_frames()), [])

    def test_real_tcp_fragment_is_complete_before_early_return(self):
        local, remote = socket.socketpair()
        client = NB.GameClient(self.codec, "loopback-only", 0)
        client.sock, client.send = local, Mock()
        state = self.states["29620"]
        body = self.codec.enc_fields(self.codec.recv["29620"], state)
        packet = struct.pack(">IH", len(body) + 2, 29620) + body
        release, failures = threading.Event(), []
        def serve():
            try:
                remote.sendall(packet[:9])
                release.wait(.08)
                remote.sendall(packet[9:])
                release.wait(2)
            except OSError as error:
                failures.append(type(error).__name__)
        worker = threading.Thread(target=serve)
        worker.start()
        started = time.monotonic()
        try:
            self.assertEqual(TF._ask(client, 29620, {}, secs=2), state)
            self.assertLess(time.monotonic() - started, .4)
            self.assertEqual(len(client.frames), 1)
            self.assertEqual(client.rx, b"")
        finally:
            release.set()
            worker.join(3)
            client.close()
            remote.close()
        self.assertFalse(worker.is_alive())
        self.assertEqual(failures, [])

    def test_claim_battle_partner_and_multipart_bag_collection_policies_are_not_shortened(self):
        for command in (24953, 25231, 29622, 11000, 11025, 20006, 21300, 23902):
            self.assertNotIn(command, TF._SINGLE_REPLY_COMMANDS)
        source = Path(__file__).resolve().parents[1] / "src_lua/game"
        for path, text in (
            ("elitematch/elitematch_model.lua", "self.orderaction_data = data"),
            ("fruit_treasure/fruit_treasure_model.lua", "self._battle_pass_info = info_data"),
            ("heaven/heaven_model.lua", "self.dial_data = data or {}"),
        ):
            self.assertIn(text, (source / path).read_text(encoding="utf-8"))


class ExhaustedBossTests(unittest.TestCase):
    def test_current_zero_free_state_does_not_poll_battle_lock_or_repeat_daily_and_boss_reads(self):
        session = GuildSession()
        session.value, session.base["count"] = 2, 0
        result = G.run_guildboss(session)
        self.assertTrue(result["ok"], result["msg"])
        self.assertTrue(result["idle"])
        self.assertEqual(result["attempted"], 0)
        self.assertEqual(session.commands(), [10400, 21300])
        self.assertEqual(result["after"], result["before"])

    def test_idle_busy_state_does_not_matter_when_no_attempt_is_available(self):
        session = GuildSession()
        session.value, session.base["count"], session.idle = 2, 0, 1
        session.overrides[20030] = RuntimeError("Fixture lock query must not run")
        result = G.run_guildboss(session)
        self.assertTrue(result["ok"], result["msg"])
        self.assertTrue(result["idle"])
        self.assertNotIn(20030, session.commands())
        self.assertEqual(session.base["buy_count"], 0)

    def test_first_challenge_without_free_count_preserves_the_existing_refusal(self):
        session = GuildSession()
        session.value, session.dps, session.base["count"] = 0, 0, 0
        result = G.run_guildboss(session)
        self.assertFalse(result["ok"])
        self.assertEqual(session.commands(), [10400, 21300])
        self.assertEqual(result["attempted"], 0)

    def test_available_free_sweep_keeps_lock_fresh_state_and_independent_consumption_checks(self):
        session = GuildSession()
        session.value, session.base["count"] = 2, 1
        result = G.run_guildboss(session)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["swept"], 1)
        self.assertIn(20030, session.commands())
        self.assertGreaterEqual(session.commands().count(10400), 3)
        self.assertGreaterEqual(session.commands().count(21300), 3)
        self.assertEqual(session.base["buy_count"], 0)

    def test_missing_or_malformed_boss_info_never_authorizes_a_shortcut(self):
        for value in (None, {}, {"count": 0}, {"count": False}):
            session = GuildSession()
            session.value, session.base["count"] = 2, 0
            session.overrides[21300] = value
            result = G.run_guildboss(session)
            self.assertFalse(result["ok"])
            self.assertEqual(result["attempted"], 0)
            self.assertNotIn(21317, session.commands())


class ExhaustedBossMainTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    setUp = MAIN.MainDailyTests.setUp
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    spin = MAIN.MainDailyTests.spin
    event = MAIN.MainDailyTests.event
    connect_fixture = MAIN.MainDailyTests.connect_fixture

    def test_actual_main_daily_worker_keeps_unfinished_boss_visible_without_lock_poll(self):
        game, boss = TailSession(), GuildSession()
        for row in game.daily:
            row["finish"] = 2
            if row["id"] == 90013:
                row.update(finish=0, progress=[{
                    "id": 1, "finish": 0, "target_val": 3, "value": 2}])
        game.daily = boss.typed(10400, {"quest_list": game.daily})["quest_list"]
        boss.base["count"] = 0
        original = game.route
        def route(command, values):
            return deepcopy(boss.base) if command == 21300 else original(command, values)
        game.client.handler = route
        self.bot = game.bot
        self.connect_fixture()
        old = TF._ask
        def immediate(*args, **kwargs):
            kwargs["quiet"] = 0
            return old(*args, **kwargs)
        with patch.object(TF, "make_r", return_value=game.reader), \
                patch.object(TF, "_ask", side_effect=immediate), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            self.assertTrue(self.window._start_worker(
                ["guildboss"], action="simple_daily", params={"guildboss": {"buy_limit": 0}}))
            self.spin(lambda: not self.window._operation_active())
        result = self.window._last_daily_result
        self.assertTrue(result.ok, result.replies)
        self.assertEqual(self.window.daily_progress.property("outcome"), "pending")
        self.assertEqual(result.done, 0)
        self.assertNotIn(20030, [command for command, _ in game.client.sent])
        self.assertIn("\u516c\u6703Boss", result.detail)
        self.assertTrue(self.window.btn_daily.isEnabled())


if __name__ == "__main__":
    unittest.main()
