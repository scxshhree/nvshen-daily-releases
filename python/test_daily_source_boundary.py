"""Daily gameplay and finalization cannot outlive their original progress source."""

from copy import deepcopy
import unittest
from unittest.mock import Mock, patch

import daily_runtime as DR
import task_feature as TF
import task_runner as TR
from task_registry import Task, TaskResult
from test_daily_reward_tail import TailSession
import test_main_daily_entry as MAIN


class DailySourceBoundaryTests(unittest.TestCase):
    def setUp(self):
        self.game = TailSession()
        self.events, self.ran = [], []
        self.stopped = False
        self.fault = None
        self.ask = TF._ask

    def change(self):
        if self.fault == "role":
            self.game.bot.role["rid"] += 1
        elif self.fault == "socket":
            self.game.client.sock = object()
        elif self.fault == "client":
            self.game.bot.cli = Mock()
        elif self.fault == "day":
            previous = self.game.client.now()
            self.game.client.now = lambda: previous + 86400
        elif self.fault == "transport":
            self.game.client._transport_err = "fixture"
        elif self.fault == "stop":
            self.stopped = True

    def flow(self, fault, stage):
        self.fault = fault
        original = self.game.client.handler

        def handler(command, values):
            reply = original(command, values)
            if stage == "initial-read" and command == 10400:
                self.change()
            if stage == "final-read" and command == 10400 and self.ran:
                self.change()
            return reply
        self.game.client.handler = handler

        def first(bot, ctx):
            self.ran.append("first")
            if stage == "task":
                self.change()
            return TaskResult(True, 1, "Fixture confirmed work")

        def second(bot, ctx):
            self.ran.append("second")
            return TaskResult(True, 1, "Fixture second work")

        def immediate(*args, **kwargs):
            kwargs["quiet"] = 0
            return self.ask(*args, **kwargs)

        tasks = {
            "first": Task("first", "Fixture First", "fixture", first),
            "second": Task("second", "Fixture Second", "fixture", second),
        }
        with patch.object(TF, "make_r", return_value=self.game.reader), \
                patch.object(TF, "_ask", side_effect=immediate), \
                patch.object(TR, "build_tasks", return_value=tasks), \
                patch.object(TR.Runner, "ensure_alive", return_value=True), \
                patch.object(DR, "finish_daily", wraps=DR.finish_daily) as finalize:
            try:
                result = DR.run_daily_flow(
                    self.game.bot, params={}, keys=["first", "second"],
                    log=lambda _: None, stop=lambda: self.stopped,
                    on_progress=self.events.append)
            except RuntimeError:
                result = TaskResult(False, 0, "Source rejected")
        return result, finalize

    def codes(self):
        return [command for command, _ in self.game.client.sent]

    def test_source_change_after_task_keeps_done_but_blocks_next_task_and_finalization(self):
        for fault in ("role", "socket", "client", "day", "transport", "stop"):
            self.setUp()
            with self.subTest(fault=fault):
                result, finalize = self.flow(fault, "task")
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 1)
                self.assertEqual(self.ran, ["first"])
                finalize.assert_not_called()
                self.assertNotIn(10406, self.codes())
                self.assertNotIn(20301, self.codes())

    def test_source_change_during_initial_progress_read_never_runs_any_task(self):
        for fault in ("role", "socket", "client", "day", "transport", "stop"):
            self.setUp()
            with self.subTest(fault=fault):
                result, finalize = self.flow(fault, "initial-read")
                self.assertFalse(result.ok)
                self.assertEqual(self.ran, [])
                finalize.assert_not_called()
                self.assertNotIn(10406, self.codes())

    def test_source_change_during_finalization_read_never_submits_old_daily_ids(self):
        for fault in ("role", "socket", "client", "day", "transport"):
            self.setUp()
            with self.subTest(fault=fault):
                result, _ = self.flow(fault, "final-read")
                self.assertFalse(result.ok)
                self.assertNotIn(10406, self.codes())
                self.assertNotIn(20301, self.codes())

    def test_unchanged_source_runs_all_tasks_and_finalizes_normally(self):
        result, finalize = self.flow(None, "task")
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.ran, ["first", "second"])
        self.assertEqual(result.done, 3)
        self.assertEqual(finalize.call_count, 1)
        self.assertEqual(self.codes().count(10406), 1)


class DailySourceMainTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    setUp = MAIN.MainDailyTests.setUp
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    connect_fixture = MAIN.MainDailyTests.connect_fixture
    spin = MAIN.MainDailyTests.spin

    def run_fault(self, fault):
        game = TailSession()
        self.bot = game.bot
        self.connect_fixture()
        ran = []
        ask = TF._ask

        def immediate(*args, **kwargs):
            kwargs["quiet"] = 0
            return ask(*args, **kwargs)

        def first(bot, ctx):
            ran.append("first")
            if fault == "day":
                now = game.client.now()
                game.client.now = lambda: now + 86400
            else:
                game.client.sock = object()
            return TaskResult(True, 1, "Fixture confirmed")

        tasks = TR.build_tasks()
        tasks.update({
            "mail": Task("mail", "郵件", "fixture", first),
            "sign": Task("sign", "簽到", "fixture",
                           lambda *_: ran.append("second") or TaskResult(True, 1))})
        with patch.object(DR, "simple_daily_profile", return_value=(["mail", "sign"], {})), \
                patch.object(TF, "make_r", return_value=game.reader), \
                patch.object(TF, "_ask", side_effect=immediate), \
                patch.object(TR, "build_tasks", return_value=tasks):
            self.window.btn_daily.click()
            self.spin(lambda: self.window._worker_mode is None)
        self.assertEqual(ran, ["first"])
        result = self.window._last_daily_result
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertFalse(any(command in (10406, 20301) for command, _ in game.client.sent))
        self.assertEqual(self.window.daily_progress.property("outcome"), "error")
        self.assertTrue(self.window.btn_daily.isEnabled())
        self.assertFalse(self.window.btn_daily_stop.isEnabled())

    def test_actual_main_cross_day_stops_daily_without_false_completion(self):
        self.run_fault("day")

    def test_actual_main_new_socket_never_submits_from_previous_progress(self):
        self.run_fault("socket")


if __name__ == "__main__":
    unittest.main()
