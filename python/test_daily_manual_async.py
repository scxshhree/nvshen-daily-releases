"""Real daily-panel widgets/workers with local tasks, no live gameplay."""

import copy
import os
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PyQt5 import QtCore, QtTest, QtWidgets
import daily_runtime as DR
import gui_bridge as GB
import license_guard as LG
import panel_daily_dungeon as D
import panel_window as PW
import task_config as TC
import task_runner as TR
from task_registry import Task, TaskResult


class DailyManualAsyncTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def setUp(self):
        self.windows, self.workers, self.events = [], [], []
        self.bot = SimpleNamespace(role={"rid": 7, "name": "FixtureParent"}, cli=object(), close=Mock())
        self.calls = []
        self.action = lambda bot, ctx: TaskResult(True, 1, "Confirmed")

        def run(bot, ctx):
            self.calls.append((threading.get_ident(), bot, ctx))
            return self.action(bot, ctx)

        self.tasks = {key: Task(key, "Fixture " + key, "fixture", run) for key in ("sign", "mail")}
        self.saved = {"sign": {"nested": [1]}}
        self.patches = [
            patch.object(D.DailyDungeonPanel, "_load_accounts"),
            patch.object(PW, "load_account_pool", return_value=[]),
            patch.object(PW, "make_reader", return_value=None),
            patch.object(TC, "load_params", side_effect=lambda: self.saved),
            patch.object(TR, "build_tasks", side_effect=lambda: self.tasks),
            patch.object(TR.Runner, "ensure_alive", return_value=True),
            patch.object(LG, "check", return_value=(True, "pass", "Local fixture")),
            patch.object(QtCore.QThread, "terminate", side_effect=AssertionError("No terminate")),
        ]
        self.addCleanup(self.cleanup)
        for item in self.patches:
            item.start()

    def cleanup(self):
        for event in self.events:
            event.set()
        for window in self.windows:
            window.request_stop_work() if isinstance(window, PW.GamePanels) else window.stop()
        for worker in self.workers:
            worker.wait(5500)
        self.app.processEvents()
        for window in reversed(self.windows):
            window.close()
            window.deleteLater()
        self.app.processEvents()
        self.app.sendPostedEvents(None, QtCore.QEvent.DeferredDelete)
        for item in reversed(self.patches):
            item.stop()

    def event(self):
        event = threading.Event()
        self.events.append(event)
        return event

    def spin(self, predicate):
        deadline = time.monotonic() + 5
        while not predicate() and time.monotonic() < deadline:
            self.app.processEvents()
            QtTest.QTest.qWait(2)
        self.assertTrue(predicate(), "Qt condition did not settle")
        self.app.processEvents()

    def panel(self):
        panel = D.DailyDungeonPanel(bot_getter=lambda: self.bot)
        self.windows.append(panel)
        return panel

    def root(self):
        with patch.object(PW, "PANEL_SPECS", [("Daily", "panel_daily_dungeon", "DailyDungeonPanel")]):
            root = PW.GamePanels()
        self.windows.append(root)
        root.attach_bot(self.bot)
        return root, root.panels[0][1]

    def start(self, panel, keys=("sign",)):
        result = panel._run_list(keys)
        if panel._worker is not None:
            self.workers.append(panel._worker)
        return result

    def test_actual_card_button_runs_off_gui_and_preserves_disabled_controls(self):
        panel, entered, release = self.panel(), self.event(), self.event()
        caller = threading.get_ident()
        panel.ed_pwd.setEnabled(False)
        ticks = []
        timer = QtCore.QTimer(panel)
        timer.timeout.connect(lambda: ticks.append(1))
        timer.start(1)

        def action(bot, ctx):
            entered.set()
            release.wait(4)
            return TaskResult(True, 1, "Confirmed")

        self.action = action
        panel._cards["sign"].btn_run.click()
        self.workers.append(panel._worker)
        self.spin(entered.is_set)
        self.spin(lambda: len(ticks) >= 3)
        self.assertNotEqual(self.calls[0][0], caller)
        self.assertFalse(panel.btn_login.isEnabled())
        self.assertFalse(panel.host.isEnabled())
        self.assertTrue(panel.btn_stop.isEnabled())
        self.assertFalse(panel.run_one("mail"))
        panel._on_login()
        panel._on_one_click_plus()
        self.assertEqual(len(self.calls), 1)
        release.set()
        self.spin(lambda: not panel.has_active_work())
        timer.stop()
        self.assertEqual(panel._daily_card_states["sign"], ("ok", "Confirmed"))
        self.assertFalse(panel.ed_pwd.isEnabled())
        self.assertTrue(panel.btn_login.isEnabled())
        self.assertFalse(panel.btn_stop.isEnabled())

    def test_done_before_thread_exit_does_not_release_root_reservation(self):
        root, panel = self.root()
        published, release = self.event(), self.event()

        def run(worker):
            worker.done.emit(1, 1)
            published.set()
            release.wait(4)
            worker._result = [("sign", TaskResult(True, 1, "Confirmed"))]

        with patch.object(D.PythonQThread, "run", run):
            self.assertTrue(self.start(panel))
            self.spin(published.is_set)
            self.assertIs(root._panel_operation, panel)
            self.assertIsNone(root.bot_getter())
            self.assertFalse(root.btn_login.isEnabled())
            self.assertTrue(panel.has_active_work())
            self.assertFalse(self.start(panel, ["mail"]))
            release.set()
            self.spin(lambda: not panel.has_active_work())
        self.assertIsNone(root._panel_operation)
        self.assertIs(root.bot_getter(), self.bot)
        self.assertTrue(root.btn_login.isEnabled())

    def test_failure_idle_is_not_success_and_unknown_task_is_retained(self):
        panel = self.panel()
        self.action = lambda bot, ctx: TaskResult(False, 0, "Denied", idle=True)
        self.start(panel, ["sign", "unknown"])
        self.spin(lambda: not panel.has_active_work())
        self.assertEqual([key for key, _ in panel._last_manual_results], ["sign", "unknown"])
        self.assertTrue(all(not row.ok for _, row in panel._last_manual_results))
        self.assertEqual(panel._daily_card_states["sign"], ("err", "Denied"))
        self.assertIn("0/2", panel.lb_state.text())

    def test_authorization_return_without_status_callback_still_updates_card(self):
        panel = self.panel()
        with patch.object(TR.Runner, "run_task", return_value=TaskResult(False, 0, "Authorization refused")):
            self.start(panel)
            self.spin(lambda: not panel.has_active_work())
        self.assertEqual(self.calls, [])
        self.assertEqual(panel._daily_card_states["sign"], ("err", "Authorization refused"))

    def test_stop_reaches_nested_task_and_keeps_remaining_unexecuted(self):
        panel, entered = self.panel(), self.event()

        def action(bot, ctx):
            entered.set()
            deadline = time.monotonic() + 4
            while not ctx["stop"]() and time.monotonic() < deadline:
                time.sleep(0.005)
            return TaskResult(False, 0, "Stopped")

        self.action = action
        self.start(panel, ["sign", "mail"])
        self.spin(entered.is_set)
        panel.btn_stop.click()
        self.spin(lambda: not panel.has_active_work())
        self.assertEqual(len(self.calls), 1)
        self.assertTrue(panel._last_manual_results[1][1].skipped)
        self.assertEqual(panel._daily_card_states["mail"][0], "skip")
        self.assertIn("0/2", panel.lb_state.text())

    def test_parameter_snapshot_does_not_mutate_saved_settings(self):
        panel = self.panel()
        before = copy.deepcopy(self.saved)

        def action(bot, ctx):
            ctx["params"]["sign"]["nested"].append(2)
            return TaskResult(True, 1, "Confirmed")

        self.action = action
        self.start(panel)
        self.spin(lambda: not panel.has_active_work())
        self.assertEqual(self.saved, before)

    def test_trial_card_selected_and_all_keep_daily_mode_without_changing_settings(self):
        self.tasks["endless2"] = Task(
            "endless2", "無盡試煉", "fixture", self.tasks["sign"].run)
        self.saved["endless2"] = {
            "daily_only": False, "resume_only": True,
            "wait_seconds": 7200, "formation": 2, "want": 4, "dry_run": True}
        before = copy.deepcopy(self.saved)
        for entry in ("card", "selected", "all"):
            with self.subTest(entry=entry):
                panel = self.panel()
                self.calls.clear()
                for card in panel._cards.values():
                    card.chk.setChecked(False)
                panel._cards["endless2"].chk.setChecked(True)
                if entry == "card":
                    panel._cards["endless2"].btn_run.click()
                elif entry == "selected":
                    panel.btn_sel.click()
                else:
                    panel.btn_all.click()
                self.workers.append(panel._worker)
                self.spin(lambda: not panel.has_active_work())
                trial = next(ctx["params"]["endless2"] for _, _, ctx in self.calls)
                self.assertTrue(trial["daily_only"])
                self.assertFalse(trial["resume_only"])
                for name in ("formation", "want", "dry_run", "wait_seconds"):
                    self.assertEqual(trial[name], before["endless2"][name])
                self.assertTrue(dict(panel._last_manual_results)["endless2"].ok)
                self.assertEqual(self.saved, before)

    def test_daily_panel_trial_override_cannot_enable_full_tracking(self):
        self.tasks["endless2"] = Task(
            "endless2", "無盡試煉", "fixture", self.tasks["sign"].run)
        panel = self.panel()
        overrides = {"endless2": {"daily_only": False, "resume_only": True}}
        before = copy.deepcopy(overrides)
        self.assertTrue(panel._run_list(["endless2"], overrides=overrides))
        self.workers.append(panel._worker)
        self.spin(lambda: not panel.has_active_work())
        self.assertTrue(self.calls[0][2]["params"]["endless2"]["daily_only"])
        self.assertFalse(self.calls[0][2]["params"]["endless2"]["resume_only"])
        self.assertEqual(overrides, before)

    def test_ladder_shortcut_preserves_saved_dry_run_target_and_stop(self):
        self.tasks["crossladder"] = Task(
            "crossladder", "跨服天梯", "fixture", self.tasks["sign"].run)
        self.saved["crossladder"] = {"dry_run": True, "times": 2, "nested": [1]}
        before = copy.deepcopy(self.saved)
        root, panel = self.root()
        entered = self.event()

        def action(bot, ctx):
            entered.set()
            deadline = time.monotonic() + 4
            while not ctx["stop"]() and time.monotonic() < deadline:
                time.sleep(.005)
            return TaskResult(False, 0, "Stopped")

        self.action = action
        panel.btn_ladder.click()
        self.workers.append(panel._worker)
        self.spin(entered.is_set)
        self.assertIs(root._panel_operation, panel)
        self.assertEqual(self.calls[0][2]["params"]["crossladder"], before["crossladder"])
        panel.btn_stop.click()
        self.spin(lambda: not panel.has_active_work())
        self.assertIsNone(root._panel_operation)
        self.assertFalse(panel._last_manual_results[0][1].ok)
        self.assertEqual(panel._daily_card_states["crossladder"], ("err", "Stopped"))
        self.assertEqual(self.saved, before)

    def test_filter_change_during_task_defers_control_deletion_until_idle(self):
        panel, entered, release = self.panel(), self.event(), self.event()
        self.action = lambda bot, ctx: (entered.set(), release.wait(4), TaskResult(True, 1, "Confirmed"))[-1]
        self.start(panel)
        self.spin(entered.is_set)
        old = panel._cards["sign"]
        panel.ed_search.setText("不存在")
        self.assertIs(panel._cards["sign"], old)
        self.assertTrue(panel._cards_dirty)
        release.set()
        self.spin(lambda: not panel.has_active_work())
        self.spin(lambda: not panel._cards)
        panel.ed_search.clear()
        self.assertEqual(panel._cards["sign"].lb_res.text(), "Confirmed")

    def test_close_waits_and_releases_only_owned_session(self):
        panel, entered, release = self.panel(), self.event(), self.event()
        owned = SimpleNamespace(close=Mock(), cli=object())
        panel._bot = panel._owned_bot = owned
        panel.show()
        self.action = lambda bot, ctx: (entered.set(), release.wait(4), TaskResult(False, 0, "Stopped"))[-1]
        self.start(panel)
        self.spin(entered.is_set)
        self.assertFalse(panel.close())
        self.assertTrue(panel.isVisible())
        owned.close.assert_not_called()
        release.set()
        self.spin(lambda: not panel.isVisible())
        owned.close.assert_called_once()
        self.bot.close.assert_not_called()

    def test_root_close_drains_manual_worker_without_closing_borrowed_main(self):
        root, panel = self.root()
        entered, release = self.event(), self.event()
        root.show()
        self.action = lambda bot, ctx: (entered.set(), release.wait(4), TaskResult(False, 0, "Stopped"))[-1]
        self.start(panel)
        self.spin(entered.is_set)
        self.assertFalse(root.close())
        release.set()
        self.spin(lambda: root._closed)
        self.assertIsNone(root._panel_operation)
        self.bot.close.assert_not_called()

    def test_constructor_and_start_failure_restore_controls_and_reservation(self):
        for method in ("constructor", "start"):
            with self.subTest(method=method):
                root, panel = self.root()
                target = patch.object(D, "PythonQThread", side_effect=RuntimeError("fixture")) if method == "constructor" else patch.object(D.PythonQThread, "start", side_effect=RuntimeError("fixture"))
                with target:
                    self.assertFalse(self.start(panel))
                self.assertFalse(panel.has_active_work())
                self.assertIsNone(root._panel_operation)
                self.assertTrue(panel.btn_login.isEnabled())
                self.assertFalse(panel._last_manual_results[0][1].ok)

    def test_worker_exit_without_results_is_failure_not_completed(self):
        panel = self.panel()
        with patch.object(D.PythonQThread, "run", lambda worker: None):
            self.start(panel)
            self.spin(lambda: not panel.has_active_work())
        self.assertFalse(panel._last_manual_results[0][1].ok)
        self.assertIn("未返回", panel._last_manual_results[0][1].detail)

    def test_incomplete_return_preserves_confirmed_result_and_missing_planned_task(self):
        panel = self.panel()

        def run(worker):
            worker._result = [("sign", TaskResult(True, 1, "Confirmed"))]

        with patch.object(D.PythonQThread, "run", run):
            self.start(panel, ["sign", "mail"])
            self.spin(lambda: not panel.has_active_work())
        self.assertTrue(panel._last_manual_results[0][1].ok)
        self.assertFalse(panel._last_manual_results[1][1].ok)
        self.assertIn("1/2", panel.lb_state.text())

    def test_short_daily_constructor_failure_releases_controls_and_root(self):
        root, panel = self.root()
        with patch.object(D, "PythonQThread", side_effect=RuntimeError("fixture")):
            panel.btn_daily.click()
        self.assertFalse(panel.has_active_work())
        self.assertIsNone(root._panel_operation)
        self.assertTrue(panel.btn_login.isEnabled())
        self.assertFalse(panel._last_daily_result.ok)

    def test_daily_login_reserves_root_and_constructor_failure_releases_it(self):
        root, panel = self.root()
        panel.cb_acc.addItem("OtherMain", {"account": "local-other", "password": "fixture", "channel": "h365"})
        with patch.object(GB, "GuiLoginWorker", side_effect=RuntimeError("fixture")):
            panel.btn_login.click()
        self.assertFalse(panel.has_active_work())
        self.assertIsNone(root._panel_operation)
        self.assertTrue(panel.btn_login.isEnabled())

    def test_short_daily_reserves_root_until_actual_finish(self):
        root, panel = self.root()
        entered, release = self.event(), self.event()

        def run(bot, **options):
            entered.set()
            release.wait(4)
            return TaskResult(True, 1, "Confirmed")

        with patch.object(DR, "run_daily_flow", side_effect=run):
            panel.btn_daily.click()
            self.workers.append(panel._worker)
            self.spin(entered.is_set)
            self.assertIs(root._panel_operation, panel)
            self.assertIsNone(root.bot_getter())
            panel._on_short_daily_done(1, 1)
            self.assertFalse(panel.btn_login.isEnabled())
            release.set()
            self.spin(lambda: not panel.has_active_work())
        self.assertIsNone(root._panel_operation)

    def test_legacy_completion_cannot_unlock_before_exit(self):
        panel, published, release = self.panel(), self.event(), self.event()

        def execute():
            panel._worker.done.emit(0, 1)
            published.set()
            release.wait(4)

        self.assertTrue(panel._lock_action_controls())
        panel._start_legacy_worker(execute)
        self.workers.append(panel._worker)
        self.spin(published.is_set)
        self.assertFalse(panel.btn_login.isEnabled())
        self.assertTrue(panel.has_active_work())
        self.assertFalse(panel.run_one("sign"))
        release.set()
        self.spin(lambda: not panel.has_active_work())
        self.assertTrue(panel.btn_login.isEnabled())


if __name__ == "__main__":
    unittest.main()
