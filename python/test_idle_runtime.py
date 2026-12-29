"""Idle reward confirmations without real accounts or game connections."""

import copy
from collections import Counter
import importlib.util
import json
from pathlib import Path
import socket
import struct
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import daily_fixes as DF
import nvshen_bot as NB


def pool(seconds=600, energy=100):
    return {"hook_time": seconds, "list": [{"bid": 7, "num": energy}]}


class IdleSession:
    def __init__(self):
        self.calls = []
        self.before, self.after = pool(), pool(0, 0)
        self.accepted = {"code": 1, "msg": ""}
        self.balance = 1000
        self.updated = 1100
        self.push = True
        self.stop = False
        self.cancel_after = None
        self.replace_after = None
        self.asset_options = []
        self.cli = SimpleNamespace(sock=object(), now=lambda: 1800000000, _transport_err=None,
            codec=NB.Codec(json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))),
            frames=[(10302, {"lev": 100, "coin": 123, "activity": 0,
                             "energy": 1000, "energy_max": 27000})])
        self.bot = SimpleNamespace(cli=self.cli, role={"rid": 7, "srv_id": "fixture", "name": "Main"})

    def assets(self, **options):
        self.asset_options.append(options)
        if options.get("refresh") and self.cli.frames:
            return copy.deepcopy(self.cli.frames[-1][1])
        return {"energy": self.balance}

    def send(self, command, values=None, **options):
        self.calls.append(command)
        if command == self.cancel_after:
            self.stop = True
        if command == self.replace_after:
            self.cli = SimpleNamespace(frames=[])
        if command == 13017:
            value = self.before if self.calls.count(13017) == 1 else self.after
        elif command == 13018:
            value = self.accepted
            if self.push:
                self.cli.frames.append((10302, {"energy": self.updated}))
        elif command == 10300:
            value = None
        else:
            raise AssertionError("Unexpected command " + str(command))
        if isinstance(value, Exception):
            raise value
        return copy.deepcopy(value)


class IdleRuntimeTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        context = patch.object(DF, "IDLE_RECEIPT_DIR", Path(folder.name) / "receipts")
        context.start()
        self.addCleanup(context.stop)

    def run_claim(self, session, **options):
        with patch.object(DF.time, "sleep"):
            return DF.claim_idle(session, **options)

    def test_acceptance_requires_new_reward_pool_reset(self):
        session = IdleSession()
        session.after = pool()
        result = self.run_claim(session)
        self.assertFalse(result["ok"])
        self.assertEqual(session.calls, [13017, 13018, 13017])
        self.assertTrue(result["accepted"])
        self.assertFalse(result["confirmed"])

    def test_confirmed_pool_and_fresh_asset_delta(self):
        session = IdleSession()
        result = self.run_claim(session)
        self.assertTrue(result["ok"], result["msg"])
        self.assertTrue(result["confirmed"])
        self.assertEqual(result["energy_gain"], 100)
        self.assertTrue(result["energy_credit_verified"])
        self.assertEqual(session.calls, [13017, 13018, 13017])
        self.assertTrue(all(x.get("refresh") is True for x in session.asset_options))

    def test_old_asset_snapshot_is_not_zero_gain_proof(self):
        session = IdleSession()
        session.push = False
        result = self.run_claim(session)
        self.assertTrue(result["ok"], result["msg"])
        self.assertTrue(result["confirmed"])
        self.assertIsNone(result["energy_gain"])
        self.assertFalse(result["energy_credit_verified"])
        self.assertNotIn(10300, session.calls)

    def test_new_unchanged_balance_does_not_prove_credit(self):
        session = IdleSession()
        session.updated = 1000
        result = self.run_claim(session)
        self.assertTrue(result["confirmed"])
        self.assertEqual(result["energy_gain"], 0)
        self.assertFalse(result["energy_credit_verified"])

    def test_invalid_unrelated_asset_push_does_not_undo_pool_confirmation(self):
        session = IdleSession()
        original = session.send

        def send(command, *args, **kwargs):
            reply = original(command, *args, **kwargs)
            if command == 13018:
                session.cli.frames.append((10302, {"energy": 1100, "_trailing": 4}))
            return reply

        with patch.object(session, "send", side_effect=send):
            result = self.run_claim(session)
        self.assertTrue(result["ok"], result["msg"])
        self.assertTrue(result["confirmed"])
        self.assertEqual(result["assetEvidence"], "invalid")
        self.assertIsNone(result["energy_gain"])
        self.assertFalse(result["energy_credit_verified"])

    def test_zero_expected_energy_is_not_credit_proof(self):
        session = IdleSession()
        session.before = {"hook_time": 600, "list": [{"bid": 5, "num": 100}]}
        session.updated = 1000
        result = self.run_claim(session)
        self.assertTrue(result["ok"], result["msg"])
        self.assertFalse(result["energy_credit_verified"])

    def test_no_positive_rewards_is_idle_without_claim(self):
        session = IdleSession()
        session.before = pool(50, 0)
        result = self.run_claim(session)
        self.assertTrue(result["ok"], result["msg"])
        self.assertTrue(result["idle"])
        self.assertFalse(result["confirmed"])
        self.assertEqual(session.calls, [13017])

    def test_preview_never_counts_claim_or_reads_assets(self):
        session = IdleSession()
        result = self.run_claim(session, dry=True)
        self.assertTrue(result["ok"], result["msg"])
        self.assertFalse(result["confirmed"])
        self.assertEqual(result["expected"], {7: 100})
        self.assertEqual(session.calls, [13017])
        self.assertEqual(session.asset_options, [])

    def test_invalid_pool_stops_before_claim(self):
        values = [None, {}, {"_dec_err": "truncated"}, pool(True),
                  {"hook_time": 5, "list": None}, pool(600, True),
                  {"hook_time": 600, "list": [{"bid": 7, "num": 1}] * 2},
                  pool(0, 100)]
        for value in values:
            session = IdleSession()
            session.before = value
            with self.subTest(value=value):
                # Each malformed fixture is independent of any prior unknown write.
                result = self.run_claim(session)
                self.assertFalse(result["ok"])
                self.assertEqual(session.calls, [13017])

    def test_unknown_or_rejected_claim_never_retried(self):
        for value in (None, {}, {"code": 0}, {"code": True},
                      {"flag": 1}, {"code": 1, "_trailing": 1}, OSError()):
            session = IdleSession()
            session.accepted = value
            with self.subTest(value=value):
                for path in DF.IDLE_RECEIPT_DIR.glob("*.json"):
                    path.unlink()
                result = self.run_claim(session)
                self.assertFalse(result["ok"])
                self.assertEqual(session.calls, [13017, 13018])

    def test_missing_post_claim_state_preserves_acceptance_only(self):
        session = IdleSession()
        session.after = None
        result = self.run_claim(session)
        self.assertFalse(result["ok"])
        self.assertTrue(result["accepted"])
        self.assertFalse(result["confirmed"])
        self.assertEqual(session.calls.count(13018), 1)

    def test_non_reset_decrease_is_not_independent_confirmation(self):
        session = IdleSession()
        session.after = pool(300, 50)
        result = self.run_claim(session)
        self.assertFalse(result["ok"])

    def test_cancellation_and_connection_change_do_not_continue(self):
        for kind, command, expected in (
                ("stop", None, []), ("stop", 13017, [13017]),
                ("stop", 13018, [13017, 13018]),
                ("replace", 13017, [13017]),
                ("replace", 13018, [13017, 13018])):
            session = IdleSession()
            for path in DF.IDLE_RECEIPT_DIR.glob("*.json"):
                path.unlink()
            if kind == "stop":
                session.stop = command is None
                session.cancel_after = command
            else:
                session.replace_after = command
            with self.subTest(kind=kind, command=command):
                result = self.run_claim(session, stop=lambda: session.stop)
                self.assertFalse(result["ok"])
                self.assertEqual(session.calls, expected)

    def test_energy_uses_newest_cache_without_resource_initialization(self):
        session = IdleSession()
        session.cli.frames.append((10302, {"energy": 1200}))
        with patch.object(DF.time, "sleep") as sleep:
            energy = DF._energy(session)
        self.assertEqual(energy, 1200)
        self.assertEqual(session.calls, [])
        self.assertEqual(session.asset_options, [{"refresh": True}])
        sleep.assert_not_called()

    def test_invalid_balances_do_not_turn_into_zero(self):
        for value in (None, True, -1, "1000"):
            session = IdleSession()
            session.cli.frames = [(10302, {"energy": value})]
            with self.subTest(value=value), patch.object(DF.time, "sleep"):
                self.assertIsNone(DF._energy(session))
                self.assertEqual(session.calls, [])

    def test_registered_task_uses_shared_confirmation_not_generic_feature(self):
        import task_feature as TF
        import task_runner as TR
        session = IdleSession()
        session.after = pool()
        with patch.object(TF, "make_r", return_value=session), patch.object(DF.time, "sleep"):
            result = TR.build_tasks()["hangji"].run(SimpleNamespace(), {
                "params": {"hangji": {"dry_run": False}}, "log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.calls, [13017, 13018, 13017])

    def test_registered_preview_does_not_count_as_done(self):
        import task_feature as TF
        import task_runner as TR
        session = IdleSession()
        with patch.object(TF, "make_r", return_value=session), patch.object(DF.time, "sleep"):
            result = TR.build_tasks()["hangji"].run(SimpleNamespace(), {
                "params": {"hangji": {"dry_run": True}}, "log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.skipped)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.calls, [13017])

    def test_registered_success_counts_one_confirmed_claim(self):
        import task_feature as TF
        import task_runner as TR
        session = IdleSession()
        with patch.object(TF, "make_r", return_value=session):
            result = TR.build_tasks()["hangji"].run(SimpleNamespace(), {
                "params": {"hangji": {"dry_run": False}}, "log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)

    def test_failed_idle_preparation_stops_dispatch_before_order_queries(self):
        import dispatch_run as D
        import task_feature as TF
        session = IdleSession()
        session.after = pool()
        with patch.object(TF, "make_r", return_value=session):
            result = D._mk_dispatch2().run(SimpleNamespace(), {"log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertEqual(session.calls, [13017, 13018, 13017])

    def test_actual_adapter_reads_newest_assets_not_its_cached_value(self):
        import task_feature as TF
        session = IdleSession()
        adapter = TF.make_r(SimpleNamespace(cli=session.cli), lambda _: None)
        adapter._assets = {"energy": 1000}
        session.cli.frames.append((10302, {"lev": 100, "coin": 123, "activity": 0,
                                              "energy": 1100}))
        self.assertEqual(DF._energy(adapter), 1100)

    def test_real_codec_socket_pair_excludes_stale_ack_and_asset_frame(self):
        import nvshen_bot as NB
        import task_feature as TF
        codec = NB.Codec(json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8")))
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        client.frames = [(13018, {"code": 1}), (10302, {
            "lev": 100, "coin": 123, "activity": 0, "energy": 1000})]
        session, original = IdleSession(), client.send

        def frame(command, values):
            body = codec.enc_fields(codec.recv[str(command)], values)
            return struct.pack(">IH", len(body) + 2, command) + body

        def send(command, values=None, **options):
            original(command, values, **options)
            reply = session.send(command, values, **options)
            packet = frame(command, reply)
            if command == 13018:
                packet = frame(10302, {"energy": 1100}) + packet
            remote.sendall(packet)

        adapter = TF.make_r(SimpleNamespace(cli=client, role={
            "rid": 7, "srv_id": "fixture", "name": "Main"}), lambda _: None)
        adapter._assets = {"energy": 1000}
        with patch.object(client, "send", side_effect=send), patch.object(TF.RShim, "MIN_GAP", 0):
            result = DF.claim_idle(adapter)
        self.assertTrue(result["ok"], result["msg"])
        self.assertTrue(result["confirmed"])
        self.assertTrue(result["energy_credit_verified"])
        self.assertEqual(result["energy_gain"], 100)
        self.assertEqual(session.calls, [13017, 13018, 13017])

    def test_idle_raw_guard_blocks_second_claim_third_read_and_other_mutations(self):
        audit = self.audit()
        counts, blocked, original = Counter(), [], Mock()
        sender = audit.idle_check_sender(original, counts, blocked)
        sender(None, 13017, b"")
        sender(None, 13018, b"")
        sender(None, 13017, b"")
        for command, body in ((13017, b""), (13018, b""), (23802, b""),
                              (13004, b""), (10406, b""), (13017, b"x")):
            with self.subTest(command=command, body=body), self.assertRaises(PermissionError):
                sender(None, command, body)
        self.assertEqual(original.call_count, 3)

    def audit(self):
        path = Path(__file__).resolve().parents[1] / "tools/python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("idle_audit_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    def test_idle_audit_invalid_scope_fails_before_credentials(self):
        audit = self.audit()
        args = SimpleNamespace(tasks="hangji", inspect="", idle_check=True, execute=False)
        with patch.object(audit, "saved_account") as saved:
            with self.assertRaises(RuntimeError):
                audit.run(args)
            saved.assert_not_called()


if __name__ == "__main__":
    unittest.main()
