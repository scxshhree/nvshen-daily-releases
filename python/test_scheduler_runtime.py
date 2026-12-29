"""Scheduler persistence and actual Main worker dispatch, with no live gameplay."""

from copy import deepcopy
from datetime import datetime, timedelta
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from PyQt5 import QtCore, QtWidgets
import scheduler as S
import nvshen_gui as GUI
import gui_bridge as GB
import account_dialog as AD
import task_runner as TR
from task_registry import Task, TaskResult
import test_main_daily_entry as MAIN


class SchedulerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.path = Path(self.folder.name) / "schedule.json"
        self.conf = patch.object(S, "CONF", str(self.path))
        self.conf.start()
        self.addCleanup(self.conf.stop)
        self.now = datetime(2026, 10, 27, 12, 0)
        self.row = S._blank()
        self.row.update(enabled=True, time="12:00", tasks=["resources"])

    def scheduler(self, callback, ready=None):
        scheduler = S.Scheduler(callback, on_ready=ready)
        scheduler.schedules = [deepcopy(self.row)]
        return scheduler

    def tick(self, scheduler, **kwargs):
        with patch.object(S, "datetime") as dt:
            dt.now.return_value = self.now
            return scheduler.tick(**kwargs)

    def test_busy_is_not_marked_and_idle_tick_dispatches_once(self):
        ready, callback = Mock(return_value=False), Mock(return_value=True)
        scheduler = self.scheduler(callback, ready)
        self.assertEqual(self.tick(scheduler), [])
        self.assertEqual(scheduler.schedules[0]["run_count"], 0)
        self.assertFalse(self.path.exists())
        ready.return_value = True
        self.assertEqual(len(self.tick(scheduler)), 1)
        self.assertEqual(len(self.tick(scheduler)), 0)
        callback.assert_called_once()
        self.assertEqual(S.load_schedules()[0]["run_count"], 1)
        self.assertEqual(S.load_schedules()[0]["dispatch_state"], "started")

    def test_callback_internal_typeerror_is_never_called_again_with_one_argument(self):
        callback = Mock(side_effect=TypeError("after a send"))
        scheduler = self.scheduler(callback)
        self.tick(scheduler)
        self.tick(scheduler)
        callback.assert_called_once()
        self.assertEqual(S.load_schedules()[0]["dispatch_state"], "unknown")
        self.assertTrue(any("TypeError" in text for text in scheduler.errors))

    def test_legacy_one_argument_callback_selected_before_dispatch(self):
        calls = []
        scheduler = self.scheduler(lambda row: calls.append(row))
        self.tick(scheduler)
        self.assertEqual(len(calls), 1)
        self.assertEqual(calls[0]["run_count"], 0)
        self.assertEqual(scheduler.schedules[0]["run_count"], 1)

    def test_explicit_not_started_rolls_back_and_can_retry_when_ready(self):
        callback = Mock(return_value=False)
        scheduler = self.scheduler(callback)
        self.assertEqual(self.tick(scheduler), [])
        self.assertEqual(S.load_schedules()[0]["run_count"], 0)
        callback.return_value = True
        self.assertEqual(len(self.tick(scheduler)), 1)
        self.assertEqual(callback.call_count, 2)

    def test_reservation_is_durable_before_callback_and_survives_restart(self):
        seen = []

        def callback(row, reason):
            seen.append(S.load_schedules()[0]["dispatch_state"])
            second = S.Scheduler(Mock(return_value=True))
            self.assertEqual(self.tick(second), [])
            second.on_due.assert_not_called()
            return True

        scheduler = self.scheduler(callback)
        self.tick(scheduler)
        self.assertEqual(seen, ["reserved"])

    def test_reservation_save_failure_never_calls_callback_or_truncates_old_file(self):
        S.save_schedules([self.row])
        before = self.path.read_bytes()
        callback = Mock(return_value=True)
        scheduler = self.scheduler(callback)
        with patch.object(S.os, "replace", side_effect=OSError("fixture")):
            self.assertEqual(self.tick(scheduler), [])
        callback.assert_not_called()
        self.assertEqual(self.path.read_bytes(), before)
        self.assertEqual(list(Path(self.folder.name).iterdir()), [self.path])
        self.assertEqual(scheduler.schedules[0]["run_count"], 0)

    def test_reentrant_tick_does_not_duplicate_a_reserved_send(self):
        calls = []

        def callback(row, reason):
            calls.append(row)
            self.assertEqual(self.tick(scheduler), [])
            return True

        scheduler = self.scheduler(callback)
        self.tick(scheduler)
        self.assertEqual(len(calls), 1)

    def test_rejected_or_raising_preflight_cannot_mark_run(self):
        for ready in (Mock(return_value=False), Mock(side_effect=ValueError("invalid"))):
            scheduler = self.scheduler(Mock(), ready)
            self.tick(scheduler)
            scheduler.on_due.assert_not_called()
            self.assertEqual(scheduler.schedules[0]["run_count"], 0)

    def test_invalid_times_days_modes_and_intervals_never_crash_or_fire(self):
        values = ({"time": "99:99"}, {"time": "08:00:00"}, {"days": [True]},
                  {"days": [7]}, {"days": [1, 1]}, {"mode": "other"},
                  {"mode": "interval", "interval_min": "2"}, {"last_run": float("nan")})
        for options in values:
            row = dict(self.row, **options)
            self.assertIsNone(S.due_reason(row, self.now))
            self.assertEqual(S.next_run(row, self.now), "-")

    def test_daily_crossday_and_interval_use_supplied_clock(self):
        row = deepcopy(self.row)
        S.mark_run(row, self.now)
        self.assertIsNone(S.due_reason(row, self.now))
        self.assertIsNotNone(S.due_reason(row, self.now + timedelta(days=1)))
        row.update(mode="interval", interval_min=2)
        self.assertIsNone(S.due_reason(row, self.now + timedelta(seconds=119)))
        self.assertIsNotNone(S.due_reason(row, self.now + timedelta(seconds=120)))
        self.assertIn("1 分 0 秒", S.next_run(row, self.now + timedelta(seconds=60)))

    def test_duplicate_schedule_identity_is_refused_not_dispatched_twice(self):
        scheduler = self.scheduler(Mock())
        scheduler.schedules.append(deepcopy(self.row))
        self.tick(scheduler)
        scheduler.on_due.assert_not_called()

    def test_manual_test_selects_only_one_due_entry(self):
        callback = Mock(return_value=True)
        scheduler = self.scheduler(callback)
        second = dict(self.row, id="second")
        scheduler.schedules.append(second)
        self.tick(scheduler, schedule_id="second")
        callback.assert_called_once()
        self.assertEqual(scheduler.schedules[0]["run_count"], 0)
        self.assertEqual(second["run_count"], 1)

    def test_ambiguous_interval_stays_blocked_across_restart_and_elapsed_days(self):
        for state in ("reserved", "unknown"):
            with self.subTest(state=state):
                row = dict(self.row, mode="interval", interval_min=1, dispatch_state=state)
                S.mark_run(row, self.now)
                self.assertTrue(S.save_schedules([row]))
                restarted = S.Scheduler(Mock(return_value=True))
                self.now += timedelta(days=2)
                self.assertEqual(self.tick(restarted), [])
                restarted.reload()
                self.assertEqual(self.tick(restarted), [])
                restarted.on_due.assert_not_called()
                self.assertIn("待检查", S.next_run(restarted.schedules[0], self.now))

    def test_unknown_daily_does_not_retry_next_day(self):
        scheduler = self.scheduler(Mock(side_effect=RuntimeError("after dispatch")))
        self.tick(scheduler)
        self.now += timedelta(days=1)
        scheduler.reload()
        self.tick(scheduler)
        scheduler.on_due.assert_called_once()

    def test_missing_saved_identity_is_not_regenerated(self):
        row = dict(self.row)
        del row["id"]
        self.assertTrue(S.save_schedules([row, "malformed"]))
        first, second = S.load_schedules(), S.load_schedules()
        self.assertEqual(first[0]["id"], None)
        self.assertEqual(first, second)
        scheduler = S.Scheduler(Mock())
        self.tick(scheduler)
        scheduler.on_due.assert_not_called()

    def test_save_cleanup_error_does_not_escape(self):
        with patch.object(S.os, "replace", side_effect=OSError("replace")), \
                patch.object(S.os, "unlink", side_effect=OSError("cleanup")):
            self.assertFalse(S.save_schedules([self.row]))


class SchedulerMainTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    spin = MAIN.MainDailyTests.spin
    event = MAIN.MainDailyTests.event

    def setUp(self):
        MAIN.MainDailyTests.setUp(self)
        self.window.bot = self.bot
        self.window._connected_account = ("fixture", "h365")
        self.bot.cli = SimpleNamespace(sock=SimpleNamespace(fileno=lambda: 7))
        self.schedule = dict(S._blank(), enabled=True, tasks=["mail"], time="12:00")

    def test_schedule_runs_actual_worker_without_changing_or_saving_manual_selection(self):
        before = self.window.checked_keys()
        done = []
        task = Task("mail", "郵件", "fixture", lambda bot, ctx: TaskResult(True, 1, "Confirmed"))
        self.window.task_batch_finished.connect(lambda mode, results: done.append((mode, results)))
        with patch.object(TR, "build_tasks", return_value={"mail": task}):
            self.assertTrue(self.window._on_schedule_due(self.schedule, "Fixture"))
            self.spin(lambda: len(done) == 1)
        self.assertEqual(done[0][0], "schedule")
        self.assertTrue(done[0][1]["mail"].ok)
        self.assertEqual(before, self.window.checked_keys())
        GUI.save_choices.assert_not_called()

    def test_busy_other_window_account_mismatch_and_dead_socket_defer(self):
        for mode in ("busy", "child", "account", "socket", "accounts"):
            with self.subTest(mode=mode):
                schedule = deepcopy(self.schedule)
                if mode == "accounts":
                    schedule["accounts"] = ["other-account"]
                target = (patch.object(self.window, "_operation_active", return_value=True) if mode == "busy" else
                          patch.object(self.window, "_other_window_active", return_value=True) if mode == "child" else
                          patch.object(self.window, "_connected_account", ("other", "h365")) if mode == "account" else
                          patch.object(self.bot.cli, "sock", None) if mode == "socket" else
                          patch.object(self.window, "_closing", False))
                with target, patch.object(self.window, "_start_worker") as start:
                    self.assertFalse(self.window._on_schedule_due(schedule))
                    start.assert_not_called()

    def test_unknown_duplicate_manual_only_and_spend_tasks_never_start(self):
        for keys in (["unknown"], ["mail", "mail"], ["guildrace"]):
            with patch.object(self.window, "_start_worker") as start:
                self.assertFalse(self.window._on_schedule_due(dict(self.schedule, tasks=keys)))
                start.assert_not_called()
        with patch("spend_guard.audit", return_value=[("date", 200, "Fixture")]), \
                patch.object(QtWidgets.QMessageBox, "question") as question:
            self.assertFalse(self.window._on_schedule_due(self.schedule))
            question.assert_not_called()

    def test_worker_start_failure_is_not_accepted_by_scheduler(self):
        with patch.object(GB.GuiTaskWorker, "start", side_effect=RuntimeError("Fixture")):
            self.assertFalse(self.window._on_schedule_due(self.schedule))
        self.assertFalse(self.window._operation_active())

    def test_opening_schedule_table_does_not_write_or_dispatch(self):
        with patch.object(S, "load_schedules", return_value=[deepcopy(self.schedule)]), \
                patch.object(S, "save_schedules") as save, \
                patch.object(QtWidgets.QDialog, "exec_", return_value=QtWidgets.QDialog.Rejected):
            self.window.on_scheduler()
        save.assert_not_called()

    def test_editor_uses_frontend_names_and_retains_saved_keys_on_accept(self):
        selected = []

        def accept(dialog):
            tasks = dialog.findChild(QtWidgets.QListWidget, "scheduleTasks")
            if tasks is not None:
                selected.extend((tasks.item(i).text(), tasks.item(i).data(QtCore.Qt.UserRole))
                                for i in range(tasks.count()))
            return QtWidgets.QDialog.Accepted

        schedule = deepcopy(self.schedule)
        with patch.object(QtWidgets.QDialog, "exec_", accept):
            self.window._edit_schedule(self.window, schedule)
        self.assertEqual(schedule["tasks"], ["mail"])
        self.assertIn(("郵件", "mail"), selected)
        self.assertNotIn("guildrace", [key for _, key in selected])

    def test_schedule_refuses_missing_disabled_duplicate_or_wrong_saved_main(self):
        for accounts in ([], [dict(MAIN.ACCOUNT, enabled=False)],
                         [MAIN.ACCOUNT, MAIN.ACCOUNT],
                         [dict(MAIN.ACCOUNT, primary_role=None)],
                         [dict(MAIN.ACCOUNT, primary_role=dict(MAIN.BINDING, rid=99))]):
            with self.subTest(accounts=accounts), patch.object(AD, "load_accounts", return_value=accounts), \
                    patch.object(self.window, "_start_worker") as start:
                self.assertFalse(self.window._on_schedule_due(self.schedule))
                start.assert_not_called()

    def test_preflight_store_and_spend_audit_failures_defer(self):
        for target in (patch.object(AD, "load_accounts", side_effect=OSError("store")),
                       patch("spend_guard.audit", side_effect=RuntimeError("audit"))):
            with target, patch.object(self.window, "_start_worker") as start:
                self.assertFalse(self.window._on_schedule_due(self.schedule))
                start.assert_not_called()

    def test_schedule_does_not_continue_stale_batch_queue(self):
        self.window._batch_queue = [dict(MAIN.ACCOUNT)]
        task = Task("mail", "郵件", "fixture", lambda bot, ctx: TaskResult(True, 1, "Confirmed"))
        done = []
        self.window.task_batch_finished.connect(lambda mode, results: done.append(mode))
        with patch.object(TR, "build_tasks", return_value={"mail": task}), \
                patch.object(self.window, "_next_batch") as advance:
            self.assertTrue(self.window._on_schedule_due(self.schedule))
            self.spin(lambda: len(done) == 1)
            advance.assert_not_called()
        self.assertEqual(len(self.window._batch_queue), 1)

    def test_scheduled_trial_overrides_legacy_long_mode_without_saving(self):
        self.window.params["endless2"] = {"daily_only": False, "resume_only": True, "num": 2}
        before = deepcopy(self.window.params)
        for key in ("endless2", "endless"):
            with patch.object(self.window, "_start_worker", return_value=True) as start:
                self.assertTrue(self.window._on_schedule_due(dict(self.schedule, tasks=[key])))
                options = start.call_args.kwargs["params"]["endless2"]
                self.assertTrue(options["daily_only"])
                self.assertFalse(options["resume_only"])
                self.assertEqual(options["num"], 2)
        self.assertEqual(self.window.params, before)
        GUI.save_choices.assert_not_called()


if __name__ == "__main__":
    unittest.main()
