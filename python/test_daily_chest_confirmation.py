"""Daily chest state and ACKs cannot credit malformed or unrelated replies."""

from concurrent.futures import ThreadPoolExecutor
from copy import deepcopy
import json
from pathlib import Path
import socket
import struct
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import daily_runtime as DR
import nvshen_bot as NB
import task_feature as TF
import task_runner as TR
import test_main_daily_entry as MAIN
import test_runtime_regression as R
from test_daily_reward_tail import TailSession


def complete_session():
    session = R.DailyTests().fixture()
    session.finish = {qid: 2 for qid in TF.QUEST_ACT}
    return session


class ChestConfirmationTests(unittest.TestCase):
    def test_empty_known_and_unknown_native_tiers_keep_existing_projection(self):
        for tiers, expected in (([], []), ([100, 25, 50, 75], list(DR.TIERS)),
                                ([25, 25, 200], [25]), ([0, 65535], [])):
            reader = SimpleNamespace(send=Mock(return_value={
                "activity_box": [{"activity": value} for value in tiers]}))
            self.assertEqual(DR.chest_snapshot(reader), expected)
            reader.send.assert_called_once_with(20300, {}, secs=8)

    def test_decoder_markers_are_not_a_confirmed_chest_state_even_when_falsey(self):
        for marker in ("_trailing", "_dec_err", "_raw", "_schema_mismatch"):
            for flag in (0, 1, "", None):
                reader = SimpleNamespace(send=Mock(return_value={
                    "activity_box": [{"activity": tier} for tier in DR.TIERS], marker: flag}))
                with self.subTest(marker=marker, flag=flag), self.assertRaises(RuntimeError):
                    DR.chest_snapshot(reader)

    def test_malformed_state_rows_fail_with_a_named_runtime_error(self):
        for rows in ([None], [25], [{}], [{"activity": True}], [{"activity": 25.0}],
                     [{"activity": "25"}], [{"activity": -1}], [{"activity": 65536}],
                     [{"activity": 25, "_trailing": 0}]):
            reader = SimpleNamespace(send=Mock(return_value={"activity_box": rows}))
            error = None
            try:
                DR.chest_snapshot(reader)
            except Exception as caught:
                error = caught
            with self.subTest(rows=rows):
                self.assertIsInstance(error, RuntimeError)

    def test_bad_preclaim_state_never_sends_a_chest_claim(self):
        session = complete_session()
        original = session.send
        def send(command, *args, **kwargs):
            if command == 20300:
                session.calls.append((command, {}))
                return {"activity_box": [{"activity": tier} for tier in DR.TIERS], "_trailing": 2}
            return original(command, *args, **kwargs)
        session.send = send
        with self.assertRaises(RuntimeError):
            DR.finish_daily(session)
        self.assertFalse(any(command in (10406, 20301) for command, _ in session.calls))

    def test_bad_claim_ack_stops_before_the_next_tier_without_replay(self):
        replies = (
            {"code": 1, "activity": 25, "_trailing": 1},
            {"code": 1, "activity": 25, "_dec_err": ""},
            {"code": True, "activity": 25},
            {"code": False, "activity": 25},
            {"code": 1, "activity": 25.0},
            {"code": 0, "activity": "25"},
            {"code": 0, "activity": 256},
            {"code": 0, "activity": 25, "msg": []},
            {"code": 1, "activity": 50},
        )
        for reply in replies:
            session = complete_session()
            original = session.send
            def send(command, args=None, **kwargs):
                if command == 20301:
                    session.calls.append((command, deepcopy(args)))
                    return deepcopy(reply)
                return original(command, args, **kwargs)
            session.send = send
            with self.subTest(reply=reply):
                outcome = DR.finish_daily(session)
                self.assertFalse(outcome["result"].ok)
                self.assertEqual(outcome["result"].done, 0)
                self.assertEqual(outcome["claimed"], [])
                self.assertEqual([body for command, body in session.calls if command == 20301],
                                 [{"activity": 25}])

    def test_valid_native_refusal_need_not_echo_the_requested_tier(self):
        session = complete_session()
        original = session.send
        def send(command, args=None, **kwargs):
            if command == 20301:
                session.calls.append((command, deepcopy(args)))
                return {"code": 0, "activity": 0, "msg": "Fixture insufficient activity"}
            return original(command, args, **kwargs)
        session.send = send
        result = DR.finish_daily(session)
        self.assertTrue(result["result"].ok)
        self.assertEqual(result["result"].done, 0)
        self.assertEqual(len(result["refused"]), 4)
        self.assertEqual(result["chests"], [])

    def test_valid_claim_still_requires_an_independent_claimed_state(self):
        session = complete_session()
        outcome = DR.finish_daily(session)
        self.assertTrue(outcome["result"].ok)
        self.assertEqual(outcome["claimed"], [25])
        self.assertEqual(outcome["chests"], [25])
        self.assertEqual(outcome["result"].done, 1)
        self.assertEqual(sum(command == 20300 for command, _ in session.calls), 2)
        session.calls.clear()
        again = DR.finish_daily(session)
        self.assertTrue(again["result"].ok)
        self.assertEqual(again["result"].done, 0)
        self.assertNotIn({"activity": 25}, [body for command, body in session.calls if command == 20301])

    def test_prior_verified_claim_is_retained_when_the_next_ack_is_corrupt(self):
        session = complete_session()
        original = session.send
        def send(command, args=None, **kwargs):
            if command == 20301 and args["activity"] == 50:
                session.calls.append((command, deepcopy(args)))
                return {"code": 1, "activity": 50, "_trailing": 3}
            return original(command, args, **kwargs)
        session.send = send
        outcome = DR.finish_daily(session)
        self.assertFalse(outcome["result"].ok)
        self.assertEqual(outcome["result"].done, 1)
        self.assertEqual(outcome["claimed"], [25])
        self.assertEqual(outcome["chests"], [25])
        self.assertEqual([args["activity"] for command, args in session.calls if command == 20301], [25, 50])

    def test_missing_claim_ack_still_stops_once_without_reissuing(self):
        session = complete_session()
        original = session.send
        def send(command, args=None, **kwargs):
            if command == 20301:
                session.calls.append((command, deepcopy(args)))
                return None
            return original(command, args, **kwargs)
        session.send = send
        result = DR.finish_daily(session)
        self.assertFalse(result["result"].ok)
        self.assertEqual(sum(command == 20301 for command, _ in session.calls), 1)
        self.assertFalse(result["claimed"])

    def test_twelve_concurrent_finalizations_do_not_share_claims_or_errors(self):
        barrier = threading.Barrier(12)
        def run(index):
            session = complete_session()
            original = session.send
            def send(command, args=None, **kwargs):
                if command == 20301 and args["activity"] == 25:
                    barrier.wait(5)
                    if index % 2:
                        session.calls.append((command, deepcopy(args)))
                        return {"code": True, "activity": 25}
                return original(command, args, **kwargs)
            session.send = send
            outcome = DR.finish_daily(session)
            self.assertEqual(outcome["result"].ok, index % 2 == 0)
            self.assertEqual(outcome["claimed"], [25] if index % 2 == 0 else [])
            self.assertEqual(sum(command == 20301 for command, _ in session.calls),
                             4 if index % 2 == 0 else 1)
            return outcome
        with ThreadPoolExecutor(max_workers=12) as pool:
            outcomes = list(pool.map(run, range(12)))
        self.assertEqual(len({id(value["errors"]) for value in outcomes}), 12)

    def test_real_fragmented_tcp_reply_rejects_trailing_bytes_without_changing_the_codec(self):
        codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        for trailing in (b"", b"\x01\x02"):
            local, remote = socket.socketpair()
            client = NB.GameClient(codec, "loopback-only", 0)
            client.sock, client.send = local, Mock()
            value = {"activity_box": [{"activity": tier} for tier in DR.TIERS]}
            body = codec.enc_fields(codec.recv["20300"], value) + trailing
            packet = struct.pack(">IH", len(body) + 2, 20300) + body
            release, errors = threading.Event(), []
            def serve():
                try:
                    remote.sendall(packet[:9])
                    release.wait(.03)
                    remote.sendall(packet[9:])
                    release.wait(2)
                except OSError as error:
                    errors.append(type(error).__name__)
            worker = threading.Thread(target=serve)
            worker.start()
            reader = SimpleNamespace(send=lambda command, values, **kwargs: TF._ask(
                client, command, values, secs=1))
            try:
                if trailing:
                    with self.assertRaises(RuntimeError):
                        DR.chest_snapshot(reader)
                    self.assertEqual(codec.decode(20300, client.frames[-1][1])["_trailing"], 2)
                else:
                    self.assertEqual(DR.chest_snapshot(reader), list(DR.TIERS))
                self.assertEqual(client.rx, b"")
                self.assertEqual(len(client.frames), 1)
            finally:
                release.set()
                worker.join(3)
                client.close()
                remote.close()
            self.assertFalse(worker.is_alive())
            self.assertEqual(errors, [])


class ChestConfirmationMainTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    setUp = MAIN.MainDailyTests.setUp
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    connect_fixture = MAIN.MainDailyTests.connect_fixture
    spin = MAIN.MainDailyTests.spin

    def test_actual_main_daily_rejects_corrupt_four_chest_state_and_restores_controls(self):
        game = TailSession()
        for row in game.daily:
            row["finish"] = 2
        original = game.route
        def route(command, values):
            reply = original(command, values)
            if command == 20300:
                reply["_trailing"] = 1
            return reply
        game.client.handler = route
        self.bot = game.bot
        self.connect_fixture()
        ask = TF._ask
        def immediate(*args, **kwargs):
            kwargs["quiet"] = 0
            return ask(*args, **kwargs)
        with patch.object(TF, "make_r", return_value=game.reader), \
                patch.object(TF, "_ask", side_effect=immediate), \
                patch.object(DR, "simple_daily_profile", return_value=([], {})), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            self.window.btn_daily.click()
            self.spin(lambda: self.window._worker_mode is None)
        result = self.window._last_daily_result
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(self.window.daily_progress.property("outcome"), "error")
        self.assertTrue(self.window.btn_daily.isEnabled())
        self.assertFalse(self.window.btn_daily_stop.isEnabled())
        self.assertFalse(any(command in (10406, 20301) for command, _ in game.client.sent))


if __name__ == "__main__":
    unittest.main()
