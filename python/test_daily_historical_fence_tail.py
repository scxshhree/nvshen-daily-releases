"""A preexisting pass refusal must not discard independent free daily rewards."""

from copy import deepcopy
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import battlepass_runtime as BP
import daily_runtime as DR
import pass_unlock as U
import task_feature as TF
import task_runner as TR
from task_registry import Task, TaskResult
from test_daily_reward_tail import TailSession
import test_main_daily_entry as MAIN


class HistoricalFenceTailTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = Path(folder.name)
        self.game = TailSession()
        self.stopped = False
        self.events = []
        original = TF._ask

        def immediate(*args, **kwargs):
            kwargs["quiet"] = 0
            return original(*args, **kwargs)

        for item in (
            patch.object(U, "RECEIPT_DIR", self.path / "receipts"),
            patch.object(TF, "make_r", return_value=self.game.reader),
            patch.object(TF, "_ask", side_effect=immediate),
            patch.object(TR.Runner, "ensure_alive", return_value=True),
        ):
            item.start()
            self.addCleanup(item.stop)
        identity = tuple(self.game.bot.role[key] for key in ("rid", "srv_id", "name"))
        self.pending = dict(query=29331, group=44, end_time=200, day=0, stage="claim", reward_id=2)
        with U.receipt(identity) as (_, write):
            write(self.pending)
        self.receipt = U.receipt_path(identity)
        self.saved = self.receipt.read_bytes()

    def run_daily(self, **kwargs):
        return DR.run_daily_flow(self.game.bot, params={}, stop=lambda: self.stopped,
                                 keys=kwargs.get("keys", ["battlepass", "festival"]),
                                 on_progress=self.events.append, log=lambda _: None)

    def codes(self):
        return [command for command, _ in self.game.client.sent]

    def test_preexisting_pass_fence_stays_failed_but_ready_festival_is_claimed_once(self):
        result = self.run_daily()
        self.assertFalse(result.ok)
        self.assertEqual(DR.daily_outcome(result), "error")
        tails = {row["key"]: row for row in result.replies if row.get("phase") == "daily_rewards"}
        self.assertFalse(tails["battlepass"]["ok"])
        self.assertTrue(tails["battlepass"].get("historicalFence"))
        self.assertTrue(tails["festival"]["ok"])
        self.assertEqual(tails["festival"]["done"], 1)
        self.assertEqual(self.codes().count(24812), 1)
        self.assertFalse(set(self.codes()) & (set(BP.QUERIES) | set(BP.CLAIMS) | {29332, 29621}))
        self.assertEqual(self.receipt.read_bytes(), self.saved)
        self.assertFalse(self.receipt.with_suffix(".lock").exists())
        self.game.client.sent.clear()
        again = self.run_daily()
        self.assertFalse(again.ok)
        self.assertNotIn(24812, self.codes())
        self.assertEqual(self.receipt.read_bytes(), self.saved)

    def test_original_lock_and_unknown_token_are_preserved_while_festival_is_checked(self):
        self.receipt.with_suffix(".lock").write_bytes(b"fixture-original-lock")
        result = self.run_daily()
        self.assertFalse(result.ok)
        self.assertEqual(self.codes().count(24812), 1)
        self.assertEqual(self.receipt.read_bytes(), self.saved)
        self.assertEqual(self.receipt.with_suffix(".lock").read_bytes(), b"fixture-original-lock")

    def test_unknown_failure_without_preexisting_refusal_never_opens_later_rewards(self):
        tasks = TR.build_tasks()
        tasks["battlepass"] = Task("battlepass", "Fixture pass", "fixture",
                                  lambda *_: TaskResult(False, 0, "Fixture unknown ACK"))
        with patch.object(TR, "build_tasks", return_value=tasks):
            result = self.run_daily()
        self.assertFalse(result.ok)
        self.assertNotIn(24810, self.codes())
        tail = next(row for row in result.replies if row.get("key") == "festival")
        self.assertTrue(tail["skipped"])

    def test_forged_counters_queries_extra_records_or_changed_receipts_fail_closed(self):
        before = U.read_receipt(tuple(self.game.bot.role[key] for key in ("rid", "srv_id")))
        summary = dict(kind="battlepass", confirmedClaims=0, remainingClaims=0,
                       confirmedUnlocks=0, pendingReceipt=deepcopy(self.pending), preexistingFence=True)
        for kind in ("no-marker", "numeric-marker", "bool-count", "claim", "query", "record", "token", "history"):
            rows, after = [deepcopy(summary)], deepcopy(before)
            if kind == "no-marker":
                del rows[0]["preexistingFence"]
            elif kind == "numeric-marker":
                rows[0]["preexistingFence"] = 1
            elif kind == "bool-count":
                rows[0]["confirmedClaims"] = False
            elif kind == "claim":
                rows[0]["confirmedClaims"] = 1
            elif kind == "query":
                rows[0]["checkedQueries"] = [29331]
            elif kind == "record":
                rows.append({"cmd": 29333})
            elif kind == "token":
                after["pending"]["reward_id"] += 1
            else:
                after["completed"]["fixture"] = {}
            with self.subTest(kind=kind):
                self.assertFalse(DR._preexisting_pass_refusal(TaskResult(False, 0, replies=rows), before, after))

    def test_festival_unknown_after_historical_fence_still_blocks_the_next_reward(self):
        self.game.ack = None
        tasks = TR.build_tasks()
        later = []
        tasks["actclaim"] = Task("actclaim", "Fixture later reward", "fixture",
                                 lambda *_: later.append(True) or TaskResult(True, 0, idle=True))
        with patch.object(TR, "build_tasks", return_value=tasks):
            result = self.run_daily(keys=["battlepass", "festival", "actclaim"])
        self.assertFalse(result.ok)
        self.assertEqual(self.codes().count(24812), 1)
        self.assertEqual(later, [])
        final = next(row for row in result.replies if row.get("key") == "actclaim")
        self.assertTrue(final["skipped"])

    def test_zero_remaining_festival_can_continue_to_next_independent_tail_without_hiding_fence(self):
        self.game.rows[0]["finish"] = 2
        tasks = TR.build_tasks()
        later = []
        tasks["actclaim"] = Task("actclaim", "Fixture later reward", "fixture",
                                 lambda *_: later.append(True) or TaskResult(True, 0, idle=True))
        with patch.object(TR, "build_tasks", return_value=tasks):
            result = self.run_daily(keys=["battlepass", "festival", "actclaim"])
        self.assertFalse(result.ok)
        self.assertNotIn(24812, self.codes())
        self.assertEqual(later, [True])
        self.assertEqual(self.receipt.read_bytes(), self.saved)

    def test_positive_or_preview_result_cannot_be_recast_as_a_historical_refusal(self):
        before = U.read_receipt(tuple(self.game.bot.role[key] for key in ("rid", "srv_id")))
        rows = [dict(kind="battlepass", confirmedClaims=0, remainingClaims=0,
                     confirmedUnlocks=0, pendingReceipt=deepcopy(self.pending), preexistingFence=True)]
        for options in ({"ok": True}, {"done": 1}, {"skipped": True}, {"manual": True}, {"idle": True}):
            with self.subTest(options=options):
                self.assertFalse(DR._preexisting_pass_refusal(TaskResult(replies=rows, **options), before, before))

    def test_source_change_or_stop_after_fence_never_queries_festival(self):
        native = BP.run_battlepass
        for kind in ("stop", "socket", "role", "day", "transport"):
            saved_role = deepcopy(self.game.bot.role)
            saved_sock, saved_now = self.game.client.sock, self.game.client.now
            self.game.client.sent.clear()
            def change(*args, **kwargs):
                result = native(*args, **kwargs)
                if kind == "stop":
                    self.stopped = True
                elif kind == "socket":
                    self.game.client.sock = object()
                elif kind == "role":
                    self.game.bot.role["rid"] += 1
                elif kind == "day":
                    self.game.client.now = lambda: saved_now() + 86400
                else:
                    self.game.client._transport_err = "fixture"
                return result
            with self.subTest(kind=kind), patch.object(BP, "run_battlepass", side_effect=change):
                result = self.run_daily()
                self.assertFalse(result.ok)
                self.assertNotIn(24810, self.codes())
            self.stopped = False
            self.game.client.sock, self.game.client.now = saved_sock, saved_now
            self.game.bot.role = saved_role
            self.game.client._transport_err = None


class HistoricalFenceMainTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    setUp = MAIN.MainDailyTests.setUp
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    spin = MAIN.MainDailyTests.spin
    event = MAIN.MainDailyTests.event
    connect_fixture = MAIN.MainDailyTests.connect_fixture

    def test_actual_main_worker_keeps_failed_pass_and_reports_independent_festival_result(self):
        fixture = HistoricalFenceTailTests()
        fixture.setUp()
        self.addCleanup(fixture.doCleanups)
        self.bot = fixture.game.bot
        self.connect_fixture()
        before = deepcopy(self.window.params), self.window.checked_keys()
        self.assertTrue(self.window._start_worker(["battlepass", "festival"], action="simple_daily", params={}))
        self.spin(lambda: not self.window._operation_active())
        result = self.window._last_daily_result
        self.assertFalse(result.ok)
        self.assertEqual(self.window.daily_progress.property("outcome"), "error")
        self.assertTrue(self.window.btn_daily.isEnabled())
        self.assertFalse(self.window.worker.isRunning())
        self.assertEqual((self.window.params, self.window.checked_keys()), before)
        tails = {row["key"]: row for row in result.replies if row.get("phase") == "daily_rewards"}
        self.assertTrue(tails["battlepass"].get("historicalFence"))
        self.assertEqual(tails["festival"]["done"], 1)
        self.assertEqual(fixture.receipt.read_bytes(), fixture.saved)


if __name__ == "__main__":
    unittest.main()
