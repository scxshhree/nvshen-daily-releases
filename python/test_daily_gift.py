"""Free daily gift: native states, single claim and pinned session regressions."""

from copy import deepcopy
import json
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import daily_rewards_runtime as R
import daily_runtime as DR
import nvshen_bot as NB
import task_config as TC
import task_feature as TF
import task_runner as TR


class GiftSession:
    def __init__(self, status=0):
        self.cli = SimpleNamespace(sock=object(), _transport_err=None)
        self.bot = SimpleNamespace(cli=self.cli, role={"rid": 1, "srv_id": "fixture", "name": "Main"})
        self.state = {"status": status}
        self.ack = {"code": 1, "msg": ""}
        self.update = True
        self.calls = []
        self.on_send = lambda command: None
        self.codec = NB.Codec(json.loads(
            Path(__file__).with_name("protos.json").read_text(encoding="utf-8")))

    def send(self, command, values=None, **kwargs):
        values = values or {}
        self.calls.append((command, values))
        fields = self.codec.send[str(command)]
        encoded = self.codec.enc_fields(fields, values)
        decoded, used = self.codec.dec_fields(fields, encoded)
        assert decoded == values and used == len(encoded)
        self.on_send(command)
        if command == 21008:
            return deepcopy(self.state)
        if command == 21009:
            if self.update:
                self.state = {"status": 1}
            return deepcopy(self.ack)
        raise AssertionError(command)


class DailyGiftTests(unittest.TestCase):
    def run_gift(self, session, params=None, stop=None):
        with patch.object(TF, "make_r", return_value=session):
            return TR.build_tasks()["dailygift"].run(session.bot, {
                "params": {"dailygift": params}, "stop": stop, "log": lambda _: None})

    def codes(self, session):
        return [code for code, _ in session.calls]

    def test_ready_zero_claims_once_and_fresh_one_confirms(self):
        session = GiftSession()
        result = self.run_gift(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.codes(session), [21008, 21009, 21008])
        claim = result.replies[1]
        self.assertTrue(claim["confirmed"])
        self.assertEqual((claim["beforeStatus"], claim["afterStatus"]), (0, 1))
        for row in result.replies:
            fields = session.codec.recv[str(row["cmd"])]
            body = session.codec.enc_fields(fields, row["reply"])
            self.assertEqual(session.codec.decode(row["cmd"], body), row["reply"])

    def test_already_claimed_one_queries_only(self):
        session = GiftSession(1)
        result = self.run_gift(session)
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual(self.codes(session), [21008])

    def test_readonly_ready_does_not_claim(self):
        session = GiftSession()
        result = self.run_gift(session, {"dry_run": True})
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertFalse(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual(self.codes(session), [21008])
        self.assertEqual(session.state, {"status": 0})

    def test_corrupt_missing_metadata_or_unknown_state_never_claims(self):
        for state in (None, {}, [], {"status": True}, {"status": "0"},
                      {"status": -1}, {"status": 2}, {"status": 256},
                      {"status": 0, "_trailing": 0}, {"status": 0, "_dec_err": "bad"},
                      {"_status": 0}, {"status": 0, 1: 1}):
            with self.subTest(state=state):
                session = GiftSession()
                session.state = state
                result = self.run_gift(session)
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(self.codes(session), [21008])

    def test_bad_option_types_do_not_send(self):
        for params in ([], False, "yes", {"dry_run": 1}, {"dry_run": "true"}):
            with self.subTest(params=params):
                session = GiftSession()
                result = self.run_gift(session, params)
                self.assertFalse(result.ok)
                self.assertEqual(session.calls, [])

    def test_refused_unknown_corrupt_or_boolean_ack_is_not_replayed(self):
        for ack in (None, {}, [], {"code": 0, "msg": "已領取"}, {"code": True, "msg": ""},
                    {"code": 256, "msg": ""}, {"code": 1}, {"code": 1, "msg": 1},
                    {"code": 1, "msg": "", "_trailing": 1}):
            with self.subTest(ack=ack):
                session = GiftSession()
                session.ack = ack
                result = self.run_gift(session)
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(self.codes(session), [21008, 21009])
                self.assertEqual(result.replies[-1]["cmd"], 21009)
                self.assertFalse(result.replies[-1]["confirmed"])

    def test_accepted_ack_without_fresh_claimed_state_is_failure(self):
        session = GiftSession()
        session.update = False
        result = self.run_gift(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(self.codes(session), [21008, 21009, 21008])

    def test_bad_postquery_keeps_attempt_without_confirming_or_retrying(self):
        for state in (None, {}, {"status": False}, {"status": 1, "_trailing": 1}):
            with self.subTest(state=state):
                session = GiftSession()
                def sent(command):
                    if command == 21008 and len(session.calls) == 3:
                        session.state = state
                session.on_send = sent
                result = self.run_gift(session)
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(self.codes(session), [21008, 21009, 21008])
                self.assertFalse(result.replies[1]["confirmed"])

    def test_stop_before_first_query_sends_nothing(self):
        session = GiftSession()
        result = self.run_gift(session, stop=lambda: True)
        self.assertFalse(result.ok)
        self.assertEqual(session.calls, [])

    def test_stop_after_query_or_claim_never_continues(self):
        for at in (1, 2, 3):
            with self.subTest(at=at):
                session = GiftSession()
                result = self.run_gift(session, stop=lambda: len(session.calls) >= at)
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(len(session.calls), at)

    def test_client_socket_role_or_transport_change_stops_before_more_work(self):
        for target in ("reader", "bot", "socket", "disconnect", "role", "transport"):
            for at in (1, 2):
                with self.subTest(target=target, at=at):
                    session = GiftSession()
                    def sent(command):
                        if len(session.calls) != at:
                            return
                        if target == "reader":
                            session.cli = SimpleNamespace(sock=object())
                        elif target == "bot":
                            session.bot.cli = SimpleNamespace(sock=object())
                        elif target == "socket":
                            session.cli.sock = object()
                        elif target == "disconnect":
                            session.cli.sock = None
                        elif target == "role":
                            session.bot.role["rid"] = 2
                        else:
                            session.cli._transport_err = "fixture transport failure"
                    session.on_send = sent
                    result = self.run_gift(session)
                    self.assertFalse(result.ok)
                    self.assertEqual(result.done, 0)
                    self.assertEqual(len(session.calls), at)

    def test_existing_transport_failure_does_not_send(self):
        session = GiftSession()
        session.cli._transport_err = "fixture"
        result = self.run_gift(session)
        self.assertFalse(result.ok)
        self.assertEqual(session.calls, [])

    def test_exception_during_claim_retains_attempt(self):
        session = GiftSession()
        def sent(command):
            if command == 21009:
                raise OSError("fixture send failed")
        session.on_send = sent
        result = self.run_gift(session)
        self.assertFalse(result.ok)
        self.assertEqual(self.codes(session), [21008, 21009])
        self.assertEqual(result.replies[-1], {"cmd": 21009, "reply": None, "confirmed": False})

    def test_legacy_planner_matches_native_status_and_rejects_bad_state(self):
        self.assertEqual(NB.plan_dailygift({"status": 0}), [(21009, {}, "每日礼")])
        self.assertEqual(NB.plan_dailygift({"status": 1}), [])
        for value in ({}, {"status": True}, {"status": "0"}, {"status": 2}):
            with self.assertRaises(ValueError):
                NB.plan_dailygift(value)

    def test_native_frontend_zero_status_and_free_claim_are_separate_from_purchase(self):
        root = Path(__file__).resolve().parents[1] / "src_lua" / "game"
        model = (root / "welfare/welfare_model.lua").read_text(encoding="utf-8")
        panel = (root / "vip/view/daily_gift_panel.lua").read_text(encoding="utf-8")
        self.assertIn("if status == 0 then", model)
        self.assertIn("if award_status == 0 then", panel)
        self.assertIn("WelfareController:getInstance():sender21009()", panel)
        self.assertIn("ActionController:getInstance():sender21016", panel)

    def test_short_daily_includes_free_gift_but_preserves_short_trial_and_saved_options(self):
        saved = {"dailygift": {"dry_run": True}, "endless2": {"daily_only": False}}
        before = deepcopy(saved)
        keys, params = DR.simple_daily_profile(saved)
        self.assertEqual(keys.count("dailygift"), 1)
        self.assertIn("dailygift", DR.DAILY_FLOW)
        self.assertTrue(params["endless2"]["daily_only"])
        self.assertFalse(params["endless2"]["resume_only"])
        self.assertTrue(params["dailygift"]["dry_run"])
        self.assertEqual(saved, before)
        self.assertEqual(TC.defaults("dailygift"), {"dry_run": False})


class DailyGiftWireGuardTests(unittest.TestCase):
    def setUp(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        import run_main_daily_session as driver
        self.guard = driver.DailyGiftGuard()
        self.codec = GiftSession().codec
        self.client = SimpleNamespace(codec=self.codec, sock=object(), frames=[])

    def state(self, value):
        body = self.codec.enc_fields(self.codec.recv["21008"], value)
        self.client.frames.append((21008, body))

    def test_one_native_ready_claim_and_no_replay_even_on_replaced_socket(self):
        self.state({"status": 0})
        self.guard.check(self.client, b"")
        self.assertEqual(len(self.guard.sent), 1)
        for replace in (False, True):
            if replace:
                self.client.sock = object()
            with self.assertRaises(PermissionError):
                self.guard.check(self.client, b"")

    def test_missing_claimed_corrupt_or_nonempty_request_never_reserves(self):
        for value in (None, {"status": 1}, {"status": 0, "_trailing": 1}):
            self.client.frames = [] if value is None else [(21008, value)]
            with self.subTest(value=value), self.assertRaises((ValueError, PermissionError)):
                self.guard.check(self.client, b"")
            self.assertEqual(self.guard.sent, set())
        self.state({"status": 0})
        with self.assertRaises(PermissionError):
            self.guard.check(self.client, b"\0")
        self.assertEqual(self.guard.sent, set())

    def test_new_bad_state_does_not_fall_back_to_older_ready_state(self):
        self.state({"status": 0})
        self.client.frames.append((21008, {"_dec_err": "fixture"}))
        with self.assertRaises(ValueError):
            self.guard.check(self.client, b"")
        self.assertEqual(self.guard.sent, set())


if __name__ == "__main__":
    unittest.main()
