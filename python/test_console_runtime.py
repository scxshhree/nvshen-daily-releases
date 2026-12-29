"""Qt task-console scheduling fixtures; no account files or game connections."""

import os
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

import threading
from types import SimpleNamespace
import unittest
from unittest.mock import MagicMock, Mock, patch

from PyQt5 import QtCore, QtWidgets
import daily_presets as DP
import panel_tasks as PT
import task_config as TC
import task_runner as TR
from task_registry import Task, TaskResult


class ConsoleRuntimeTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def test_preset_submits_full_ordered_list_once_without_card_or_timer_execution(self):
        card = SimpleNamespace(run_task=Mock())
        panel = SimpleNamespace(
            _worker=None, _daily_key=lambda: "fixture", append_log=Mock(),
            _refresh_cards_params=Mock(), run_keys=Mock(),
            _cards={"visible": card})
        keys = ["visible", "not-built", "visible", "missing"]
        params = {"fixture": {"enabled": True}}
        with patch.object(DP, "apply", return_value={"ok": True, "tasks": keys}), \
                patch.object(TC, "load_params", return_value=params), \
                patch.object(PT.QtCore.QTimer, "singleShot") as timer:
            PT.TaskConsolePanel._on_daily_apply_and_run(panel)
        panel.run_keys.assert_called_once_with(keys)
        self.assertIs(panel._params, params)
        card.run_task.assert_not_called()
        timer.assert_not_called()

    def test_busy_console_does_not_apply_another_preset_to_running_tasks(self):
        panel = SimpleNamespace(_worker=SimpleNamespace(isRunning=lambda: True),
                                append_log=Mock())
        with patch.object(DP, "apply") as apply:
            PT.TaskConsolePanel._on_daily_apply_and_run(panel)
        apply.assert_not_called()

    def test_apply_and_revert_refresh_executor_parameters_not_only_cards(self):
        for operation, patch_name in (
                (PT.TaskConsolePanel._on_daily_apply, "apply"),
                (PT.TaskConsolePanel._on_daily_revert, "revert")):
            with self.subTest(operation=patch_name):
                panel = SimpleNamespace(
                    _worker=None, _daily_key=lambda: "fixture", append_log=Mock(),
                    _refresh_cards_params=Mock(), _params={"old": True})
                updated = {"updated": {"value": 2}}
                with patch.object(DP, patch_name, return_value={"ok": True}), \
                        patch.object(TC, "load_params", return_value=updated):
                    operation(panel)
                self.assertIs(panel._params, updated)
                panel._refresh_cards_params.assert_called_once()

    def test_apply_and_revert_refuse_to_modify_parameters_during_execution(self):
        panel = SimpleNamespace(
            _worker=SimpleNamespace(isRunning=lambda: True), append_log=Mock())
        with patch.object(DP, "apply") as apply, patch.object(DP, "revert") as revert:
            PT.TaskConsolePanel._on_daily_apply(panel)
            PT.TaskConsolePanel._on_daily_revert(panel)
        apply.assert_not_called()
        revert.assert_not_called()

    def test_single_key_also_uses_background_executor_not_lazy_card(self):
        panel = SimpleNamespace(run_keys=Mock(return_value=True), _cards={})
        self.assertTrue(PT.TaskConsolePanel._run_one_key(panel, "not-built"))
        panel.run_keys.assert_called_once_with(["not-built"])

    def run_worker(self, keys, cancel=False, stopped=False, startup_error=False):
        worker = PT._RunWorker(object(), keys, params={})
        totals, statuses, executions = [], [], []
        worker.all_done.connect(lambda ok, total: totals.append((ok, total)))
        worker.task_done.connect(lambda *row: statuses.append(row))
        caller_thread = threading.get_ident()

        def action(key):
            def execute(bot, ctx):
                self.assertNotEqual(threading.get_ident(), caller_thread)
                self.assertFalse(ctx["stop"]())
                executions.append(key)
                if cancel:
                    worker.stop()
                    self.assertTrue(ctx["stop"]())
                    return TaskResult(False, 0, "cancelled")
                return TaskResult(True, 0, "verified idle", idle=True)
            return execute

        tasks = {key: Task(key, key, "fixture", action(key))
                 for key in ("alpha", "hidden")}
        if stopped:
            worker.stop()
        with patch.object(TR, "build_tasks", return_value=tasks,
                          side_effect=RuntimeError("fixture") if startup_error else None), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            worker.start()
            self.assertTrue(worker.wait(5000))
            self.app.processEvents()
        result = (executions, totals, statuses, dict(worker.details))
        worker.deleteLater()
        self.app.processEvents()
        return result

    def test_worker_executes_all_registry_keys_including_hidden_and_repeated_tasks(self):
        ran, totals, statuses, _ = self.run_worker(["alpha", "hidden", "alpha"])
        self.assertEqual(ran, ["alpha", "hidden", "alpha"])
        self.assertEqual(totals, [(3, 3)])
        self.assertEqual(len(statuses), 3)

    def test_unknown_console_task_is_a_failure_in_the_original_total(self):
        ran, totals, statuses, details = self.run_worker(["alpha", "missing"])
        self.assertEqual(ran, ["alpha"])
        self.assertEqual(totals, [(1, 2)])
        self.assertIn(("missing", False, "失败"), statuses)
        self.assertIn("未知任务", details["missing"])

    def test_stop_reaches_inner_task_and_reports_every_unexecuted_key(self):
        ran, totals, statuses, details = self.run_worker(
            ["alpha", "hidden", "missing"], cancel=True)
        self.assertEqual(ran, ["alpha"])
        self.assertEqual(totals, [(0, 3)])
        self.assertIn(("hidden", False, "未执行"), statuses)
        self.assertIn(("missing", False, "未执行"), statuses)
        self.assertEqual(set(details), {"alpha", "hidden", "missing"})

    def test_stopped_worker_does_not_execute_any_task(self):
        ran, totals, statuses, _ = self.run_worker(["alpha", "hidden"], stopped=True)
        self.assertEqual(ran, [])
        self.assertEqual(totals, [(0, 2)])
        self.assertEqual(len(statuses), 2)

    def test_startup_failure_populates_all_task_errors(self):
        ran, totals, statuses, details = self.run_worker(
            ["alpha", "missing"], startup_error=True)
        self.assertEqual(ran, [])
        self.assertEqual(totals, [(0, 2)])
        self.assertEqual(set(details), {"alpha", "missing"})
        self.assertTrue(all(row[1:] == (False, "失败") for row in statuses))

    def test_run_keys_does_not_silently_filter_unknown_requested_tasks(self):
        panel = SimpleNamespace(
            _tasks={"alpha": object()}, _worker=None, _current_bot=lambda: object(),
            _status={}, _cards={}, _ensure_cards=Mock(), progress=MagicMock(),
            _params={}, _formation=0, append_log=Mock(), _on_task_done=Mock(),
            _on_progress=Mock(), _on_all_done=Mock(), _on_thread_finished=Mock(),
            _set_running_ui=Mock())
        worker = MagicMock()
        keys = ["alpha", "missing"]
        with patch.object(PT, "_RunWorker", return_value=worker) as factory:
            self.assertTrue(PT.TaskConsolePanel.run_keys(panel, keys))
        self.assertEqual(factory.call_args.args[1], keys)
        worker.start.assert_called_once()

    def test_console_run_all_excludes_manual_only_operation(self):
        panel = SimpleNamespace(
            visible_keys=lambda: ["alpha", "guildrace", "hidden"],
            run_keys=Mock(), append_log=Mock())
        PT.TaskConsolePanel.run_all(panel)
        panel.run_keys.assert_called_once_with(["alpha", "hidden"])

    def test_failed_idle_result_cannot_render_ready(self):
        self.assertEqual(PT._state_of_result(TaskResult(False, 0, idle=True)),
                         ("fail", "失败"))
        self.assertEqual(PT._state_of_status_text(False, "完成 1"), "fail")

    def test_actual_panel_runs_filtered_out_preset_task_on_qthread(self):
        ran = []
        caller = threading.get_ident()

        def action(key):
            def execute(bot, ctx):
                ran.append((key, threading.get_ident()))
                return TaskResult(True, 0, "verified idle", idle=True)
            return execute

        tasks = {key: Task(key, key, "fixture", action(key))
                 for key in ("alpha", "hidden")}
        with patch.object(TR, "build_tasks", return_value=tasks), \
                patch.object(TR.Runner, "ensure_alive", return_value=True), \
                patch.object(TC, "load_params", return_value={}), \
                patch.object(PT, "load_presets", return_value={}), \
                patch.object(DP, "list_presets", return_value=[]), \
                patch.object(PT.TaskConsolePanel, "_fill_accounts"), \
                patch.object(DP, "apply", return_value={
                    "ok": True, "tasks": ["alpha", "hidden"]}):
            panel = PT.TaskConsolePanel(bot_getter=lambda: object())
            panel.ed_search.setText("alpha")
            panel.refresh_cards()
            self.app.processEvents()
            self.assertIn("alpha", panel._cards)
            self.assertNotIn("hidden", panel._cards)
            panel.cb_daily.addItem("fixture", "fixture")
            panel._on_daily_apply_and_run()
            worker = panel._worker
            self.assertIsInstance(worker, PT._RunWorker)
            self.assertTrue(worker.wait(5000))
            self.app.processEvents()
            self.assertEqual([key for key, _ in ran], ["alpha", "hidden"])
            self.assertTrue(all(thread != caller for _, thread in ran))
            self.assertEqual(panel._status["hidden"]["state"], "ready")
            self.assertEqual(panel.progress.maximum(), 2)
            self.assertEqual(panel.progress.value(), 2)
            self.assertTrue(panel.btn_run_all.isEnabled())
            self.assertIn("2/2 个任务成功或已就绪", panel.log_box.toPlainText())
            panel.close()
            panel.deleteLater()
            self.app.processEvents()


if __name__ == "__main__":
    unittest.main()
