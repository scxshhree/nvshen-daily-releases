"""Independent daily-tail evidence and wire ceilings, using native Codec fixtures."""

from collections import Counter
from copy import deepcopy
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import battlepass_runtime as BP
import daily_runtime as DR
import task_feature as TF
import task_runner as TR
import pass_unlock as U
from test_daily_pass_tail import PassTailSession

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import daily_pass_evidence as E


class DailyPassEvidenceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        temporary = tempfile.TemporaryDirectory()
        cls.addClassCleanup(temporary.cleanup)
        replacement = patch.object(U, "RECEIPT_DIR", Path(temporary.name) / "receipts")
        replacement.start()
        cls.addClassCleanup(replacement.stop)
        cls.game = PassTailSession()
        ask = TF._ask

        def immediate(*args, **kwargs):
            kwargs["quiet"] = 0
            return ask(*args, **kwargs)

        with patch.object(TF, "make_r", return_value=cls.game.reader), \
                patch.object(TF, "_ask", side_effect=immediate), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            cls.result = DR.run_daily_flow(
                cls.game.bot, params={}, keys=list(DR.PASS_REWARD_KEYS), log=lambda _: None)
            cls.independent = E.snapshot(cls.game.reader)
        if not cls.result.ok:
            raise AssertionError(cls.result.detail)

    def verify(self, records=None, independent=None, elapsed=0):
        return E.confirmed(
            deepcopy(self.result.replies if records is None else records),
            deepcopy(self.independent if independent is None else independent),
            self.game.client.codec, self.game.client.now(), elapsed)

    def test_native_independent_states_and_both_earned_tails_match(self):
        self.assertTrue(self.verify())
        self.assertEqual(set(self.independent["passes"]), set(map(str, BP.QUERIES)))
        self.assertEqual([row["done"] for row in self.result.replies
                          if row.get("key") in DR.PASS_REWARD_KEYS], [3, 5])

    def test_missing_failed_wrong_phase_or_pending_tail_never_confirms(self):
        for key in DR.PASS_REWARD_KEYS:
            for change in ("missing", "failed", "phase", "pending"):
                records = deepcopy(self.result.replies)
                row = next(row for row in records if row.get("key") == key)
                if change == "missing":
                    records.remove(row)
                elif change == "failed":
                    row["ok"] = False
                elif change == "phase":
                    row["phase"] = "gameplay"
                else:
                    field = "remaining" if key == "orderact" else "remainingClaims"
                    row["verification"][0][field] = 1
                self.assertFalse(self.verify(records=records), (key, change))

    def test_independent_order_cycle_or_counter_drift_never_confirms(self):
        for field in ("cur_day", "period", "exp"):
            state = deepcopy(self.independent)
            state["order"]["base"][field] += 1
            self.assertFalse(self.verify(independent=state), field)

    def test_independent_new_earned_reward_is_not_no_pending(self):
        state = deepcopy(self.independent)
        state["passes"]["24952"]["list"][0]["award_status"] = 0
        self.assertFalse(self.verify(independent=state))
        state = deepcopy(self.independent)
        state["order"]["rewards"]["reward_list"][0]["status"] = 0
        self.assertFalse(self.verify(independent=state))

    def test_pass_relative_timer_can_tick_but_cannot_renew_or_drop_arbitrarily(self):
        for command in ("29331", "29620"):
            state = deepcopy(self.independent)
            state["passes"][command]["end_time"] -= 5
            self.assertTrue(self.verify(independent=state, elapsed=2))
            self.assertFalse(self.verify(independent=state, elapsed=0))
            state["passes"][command]["end_time"] += 6
            self.assertFalse(self.verify(independent=state, elapsed=20))

    def test_real_festival_tail_time_is_part_of_independent_pass_comparison_window(self):
        root = Path(__file__).resolve().parents[1]
        report = json.loads((root / "reports/python-newday-main1-reconcile-20261029.json").read_text(
            encoding="utf-8"))
        records, state = report["tasks"], report["independentPasses"]
        codec = self.game.client.codec
        self.assertFalse(E.confirmed(records, state, codec, state["observed"], 0))
        self.assertTrue(E.confirmed(records, state, codec, state["observed"], report["seconds"]))
        changed = deepcopy(state)
        changed["passes"]["29331"]["end_time"] -= int(report["seconds"]) + 4
        self.assertFalse(E.confirmed(records, changed, codec, state["observed"], report["seconds"]))

    def test_absent_query_record_or_progress_drift_is_not_full_verification(self):
        for command in BP.QUERIES:
            records = deepcopy(self.result.replies)
            row = next(row for row in records if row.get("key") == "battlepass")
            row["verification"] = [record for record in row["verification"]
                                   if record.get("cmd") != command]
            self.assertFalse(self.verify(records=records))
        state = deepcopy(self.independent)
        state["passes"]["29620"]["activity"] += 1
        self.assertFalse(self.verify(independent=state))


class DailyPassWireTests(unittest.TestCase):
    def setUp(self):
        self.game = PassTailSession()
        self.client, self.guard = self.game.client, E.DailyPassGuard()
        self.counts = Counter({10400: 2, 20300: 2})
        self.client.frames = [
            (command, deepcopy(value)) for command, value in (
                (28700, self.game.order.base), (28703, self.game.order.levels),
                (28706, self.game.order.cards))] + [
            (command, deepcopy(state)) for command, state in self.game.passes.states.items()]

    def send(self, command=28704, values=None):
        if values is None:
            values = {"id": 3}
        body = self.client.codec.enc_fields(self.client.codec.send[str(command)], values)
        self.guard.check(self.client, command, body, self.counts)

    def test_claim_is_blocked_before_both_daily_finalization_reads(self):
        for command in (10400, 20300):
            self.counts[command] = 1
            with self.assertRaises(PermissionError):
                self.send()
            self.counts[command] = 2
        self.assertEqual(self.guard.order.sent, set())
        self.send()
        self.assertEqual(self.guard.order.sent, {(28704, 3)})

    def test_each_family_refuses_unknown_ack_replay(self):
        self.send()
        with self.assertRaises(PermissionError):
            self.send()
        self.send(24953, {"id": 0})
        with self.assertRaises(PermissionError):
            self.send(24953, {"id": 0})

    def test_no_activation_purchase_or_draw_and_no_locked_track_claim(self):
        for command in (28701, 28705, 24951, 29332, 29621, 25230):
            with self.assertRaises(PermissionError):
                self.guard.check(self.client, command, b"", self.counts)
        for command, raw in self.client.frames:
            if command == 29620:
                raw.update(junior_status=0, senior_status=0)
        with self.assertRaises(PermissionError):
            self.send(29622, {"reward_id": 1})

    def test_twenty_write_ceiling_and_original_socket_are_required(self):
        self.guard.order.maximum = 1
        self.send()
        with self.assertRaises(PermissionError):
            self.send(values={"id": 4})
        self.assertEqual(self.guard.passes.maximum, 20)
        self.guard.order.maximum = 20
        self.client.sock = object()
        with self.assertRaises(PermissionError):
            self.send(values={"id": 4})


class OwnedResourceProbeTests(unittest.TestCase):
    def setUp(self):
        self.game = PassTailSession()
        from test_shop_queries import shop_fixture
        self.fresh = shop_fixture(self.game.client.codec.recv["10302"])
        self.fresh.update(lev=100, coin=12, activity=120)
        TF._TRANSPORT_ERRORS[:] = [(0, "FixtureOldSocketFailure")]
        self.addCleanup(lambda: TF._TRANSPORT_ERRORS.__setitem__(slice(None), []))

    def test_connect_probe_reads_current_client_without_recursive_recovery_or_clearing_old_error(self):
        self.game.client.frames.append((10302, deepcopy(self.fresh)))
        with patch.object(TR, "ask") as ask, \
                patch.object(TR.Runner, "_do_reconnect") as reconnect:
            result, resources = E.owned_resource_probe(self.game.bot)
        self.assertTrue(result.ok)
        self.assertEqual(resources, self.fresh)
        self.assertEqual(list(TF._TRANSPORT_ERRORS), [(0, "FixtureOldSocketFailure")])
        reconnect.assert_not_called()
        ask.assert_not_called()
        self.game.bot.ol.fetch_roles.assert_not_called()

    def test_missing_or_corrupt_latest_push_never_falls_back_to_bot_cache(self):
        self.game.bot.assets = deepcopy(self.fresh)
        self.game.client.frames = []
        for value in (None, {}, {"lev": 100}, dict(self.fresh, activity=True)):
            self.game.client.frames = ([] if value is None else [(10302, value)])
            with self.assertRaises((ValueError, RuntimeError)):
                E.owned_resource_probe(self.game.bot)
        self.game.client.frames = [(10302, self.fresh), (10302, {})]
        with self.assertRaises(ValueError):
            E.owned_resource_probe(self.game.bot)

    def test_changed_socket_during_registered_resource_read_is_rejected(self):
        self.game.client.frames.append((10302, deepcopy(self.fresh)))
        task = TR.build_tasks()["resources"]
        run = task.run

        def changed(*args, **kwargs):
            self.game.client.sock = object()
            return run(*args, **kwargs)

        task.run = changed
        with patch.object(TR, "build_tasks", return_value={"resources": task}):
            with self.assertRaises(RuntimeError):
                E.owned_resource_probe(self.game.bot)


if __name__ == "__main__":
    unittest.main()
