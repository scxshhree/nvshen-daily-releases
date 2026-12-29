"""Isolated Qt worker tests. No user-window input and no live game connection."""

import os
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

import unittest
import threading
from pathlib import Path
import tempfile
from types import SimpleNamespace
from unittest.mock import patch

from PyQt5 import QtCore, QtWidgets

import daily_runtime as DR
import gui_bridge as GB
import panel_daily_dungeon as PD
import task_config as TC
import task_feature as TF
import task_runner as TR
import nvshen_gui as GUI
from session_log import SessionLog, redact
from task_registry import Task, TaskResult


class PanelStub(PD.DailyDungeonPanel):
    def __init__(self):
        with patch.object(PD.DailyDungeonPanel, "_load_accounts"):
            super().__init__()
        self.logs = []
        self.results = None
        self.finished = False
        self._stop = False

    def _log_line(self, text):
        self.logs.append(text)

    def _on_done(self, ok, total):
        super()._on_done(ok, total)
        self.results = (ok, total)

    def _on_thread_finished(self):
        super()._on_thread_finished()
        self.finished = True


class LogWindow(GUI.MainWindow):
    def __init__(self):
        QtWidgets.QMainWindow.__init__(self)
        self._log_buf = []
        self._log_buf_dash = []
        self._log_timer = None
        self.txt_log = QtWidgets.QPlainTextEdit(self)
        self.lb_multi_sum = QtWidgets.QLabel(self)
        self._queued_log.connect(self.log, QtCore.Qt.QueuedConnection)
        self._config_status.connect(self._show_config_status,
                                    QtCore.Qt.QueuedConnection)


class GUIFlowTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def run_flow(self, keys, cancel=False):
        panel = PanelStub()
        ran = []

        def action(key):
            def execute(bot, ctx):
                ran.append(key)
                if cancel:
                    panel._stop = True
                return TaskResult(True, 1, "confirmed")
            return execute

        tasks = {key: Task(key, key, "test", action(key))
                 for key in ("alpha", "omega", "actdaily")}
        session = SimpleNamespace(assets=lambda **kwargs: {"activity": 999})
        with patch.object(TR, "build_tasks", return_value=tasks), \
                patch.object(TR.Runner, "ensure_alive", return_value=True), \
                patch.object(TC, "load_params", return_value={}), \
                patch.object(TF, "make_r", return_value=session), \
                patch.object(DR, "finish_daily", return_value={
                    "result": TaskResult(True, 0, "checked", idle=True)}) as finish:
            PD.DailyDungeonPanel._run_flow(panel, keys, {}, bot=object())
            self.assertTrue(panel._worker.wait(5000))
            self.app.processEvents()
            finalized = finish.call_count
        self.assertTrue(panel.finished)
        result = panel.results
        panel.deleteLater()
        self.app.processEvents()
        return ran, result, finalized

    def test_background_logs_only_start_timer_on_gui_thread(self):
        window = LogWindow()
        worker = threading.Thread(target=lambda: [
            window.log(f"worker-line-{i}") for i in range(20)])
        worker.start()
        worker.join(2)
        self.assertFalse(worker.is_alive())
        self.assertEqual(window._log_buf, [])
        self.assertIsNone(window._log_timer)
        self.app.processEvents()
        self.assertIsNotNone(window._log_timer)
        self.assertEqual(window._log_timer.thread(), self.app.thread())
        window._flush_log()
        self.assertEqual(window.txt_log.toPlainText().count("worker-line-"), 20)
        window.deleteLater()
        self.app.processEvents()

    def test_background_config_status_is_queued_to_gui_thread(self):
        window = LogWindow()
        worker = threading.Thread(target=lambda: window._config_status.emit("updated"))
        worker.start()
        worker.join(2)
        self.assertFalse(worker.is_alive())
        self.assertEqual(window.lb_multi_sum.text(), "")
        self.app.processEvents()
        self.assertEqual(window.lb_multi_sum.text(), "updated")
        window.deleteLater()
        self.app.processEvents()

    def test_log_is_persisted_before_delayed_widget_flush(self):
        with tempfile.TemporaryDirectory() as temp:
            window = LogWindow()
            window._session_log = SessionLog(temp)
            window.ed_password = QtWidgets.QLineEdit(window)
            window.ed_password.setText("fixture-private-password")
            window.log("failure fixture-private-password token=fixture-secret")
            self.assertEqual(window.txt_log.toPlainText(), "")
            text = window._session_log.path.read_text(encoding="utf-8")
            self.assertIn("failure", text)
            self.assertNotIn("fixture-private-password", text)
            self.assertNotIn("fixture-secret", text)
            window._flush_log()
            self.assertNotIn("fixture-private-password",
                             window.txt_log.toPlainText())
            window._session_log.close()
            window.deleteLater()
            self.app.processEvents()

    def test_disk_failure_keeps_ui_log_and_warns_only_once(self):
        window = LogWindow()
        sink = SimpleNamespace(write=lambda text: False)
        window._session_log = sink
        window.log("first diagnostic")
        window.log("second diagnostic")
        window._flush_log()
        text = window.txt_log.toPlainText()
        self.assertIn("first diagnostic", text)
        self.assertIn("second diagnostic", text)
        self.assertEqual(text.count("自动保存失败"), 1)
        window.deleteLater()
        self.app.processEvents()

    def test_high_activity_does_not_skip_requested_gameplay(self):
        ran, result, finalized = self.run_flow(["alpha", "omega"])
        self.assertEqual(ran, ["alpha", "omega"])
        self.assertEqual(result, (2, 2))
        self.assertEqual(finalized, 1)

    def test_cancelled_flow_does_not_claim_everything_completed(self):
        ran, result, finalized = self.run_flow(["alpha", "omega"], cancel=True)
        self.assertEqual(ran, ["alpha"])
        self.assertEqual(result, (1, 2))
        self.assertEqual(finalized, 0)

    def test_missing_task_remains_in_planned_total(self):
        ran, result, finalized = self.run_flow(["alpha", "missing", "omega"])
        self.assertEqual(ran, ["alpha", "omega"])
        self.assertEqual(result, (2, 3))

    def test_final_submission_is_not_deduplicated_before_new_gameplay(self):
        ran, result, finalized = self.run_flow(["actdaily", "alpha", "actdaily"])
        self.assertEqual(ran, ["actdaily", "alpha", "actdaily"])
        self.assertEqual(result, (3, 3))

    def run_card_list(self, keys, cancel=False, failure=False):
        panel = PanelStub()
        panel._get_bot = lambda: None
        ran, callbacks = [], []

        def action(bot, ctx):
            ran.append("known")
            callbacks.append(ctx.get("stop"))
            if cancel:
                panel._stop = True
            return TaskResult(not failure, 0, "fixture", idle=True)

        tasks = {"known": Task("known", "known", "fixture", action)}
        with patch.object(TR, "build_tasks", return_value=tasks), \
                patch.object(TR.Runner, "ensure_alive", return_value=True), \
                patch.object(TC, "load_params", return_value={}), \
                patch.object(DR, "finish_daily") as finalize:
            PD.DailyDungeonPanel._run_list(panel, keys, bot=object())
            self.assertTrue(panel._worker.wait(5000))
            self.app.processEvents()
            finalize.assert_not_called()
        self.assertTrue(panel.finished)
        result = panel.results
        panel.deleteLater()
        self.app.processEvents()
        return ran, result, callbacks

    def test_card_list_keeps_missing_task_in_planned_total(self):
        ran, result, callbacks = self.run_card_list(["missing", "known"])
        self.assertEqual(ran, ["known"])
        self.assertEqual(result, (1, 2))
        self.assertTrue(callable(callbacks[0]))

    def test_card_list_cancellation_propagates_without_shrinking_total(self):
        ran, result, callbacks = self.run_card_list(["known", "known"], cancel=True)
        self.assertEqual(ran, ["known"])
        self.assertEqual(result, (1, 2))
        self.assertTrue(callbacks[0]())

    def test_card_list_does_not_hide_failed_idle_result(self):
        _, result, _ = self.run_card_list(["known"], failure=True)
        self.assertEqual(result, (0, 1))

    def test_worker_keeps_unknown_task_in_results(self):
        worker = GB.GuiTaskWorker(None, ["missing"], params={})
        reports = []
        worker.done.connect(reports.append)
        with patch.object(TR, "build_tasks", return_value={}):
            worker.run()
        self.assertIn("missing", reports[0])
        self.assertFalse(reports[0]["missing"].ok)

    def test_worker_retains_cancelled_tasks_as_unexecuted(self):
        worker = GB.GuiTaskWorker(None, ["first", "second"], params={})
        worker.stop()
        reports = []
        worker.done.connect(reports.append)
        with patch.object(TR, "build_tasks", return_value={}):
            worker.run()
        self.assertEqual(set(reports[0]), {"first", "second"})
        self.assertTrue(all(not result.ok and result.done == 0
                            for result in reports[0].values()))

    def test_worker_exception_is_not_dropped_from_results(self):
        worker = GB.GuiTaskWorker(None, ["first"], params={})
        reports = []
        worker.done.connect(reports.append)
        task = Task("first", "first", "test", lambda *a: None)
        with patch.object(TR, "build_tasks", return_value={"first": task}), \
                patch.object(TR.Runner, "run_task", side_effect=ValueError("synthetic")):
            worker.run()
        self.assertFalse(reports[0]["first"].ok)


class SessionLogTests(unittest.TestCase):
    def test_redacts_credentials_without_hiding_protocol_status(self):
        text = (
            'password="private password" pw=private-pw token=private-token '
            "'access_token': 'private-access' refresh_token=private-refresh "
            "Authorization: Bearer private.bearer logsign=private-sign "
            "credential=private-credential sdk_code=private-sdk "
            "code=privateCode123 code=1 command=10302"
        )
        clean = redact(text)
        for secret in ("private password", "private-pw", "private-token",
                       "private-access", "private-refresh", "private.bearer",
                       "private-sign", "private-credential", "private-sdk",
                       "privateCode123"):
            self.assertNotIn(secret, clean)
        self.assertIn("code=1 command=10302", clean)

    def test_rotation_is_bounded_and_retains_latest_errors(self):
        with tempfile.TemporaryDirectory() as temp:
            sink = SessionLog(temp, max_bytes=100)
            for i in range(20):
                self.assertTrue(sink.write(f"{i}: " + "x" * 50))
            self.assertIn("19:", sink.path.read_text(encoding="utf-8"))
            self.assertLessEqual(len(list(Path(temp).glob("*"))), 3)
            sink.close()
            self.assertFalse(sink.write("after close"))

    def test_each_window_has_independent_log_even_in_same_process(self):
        with tempfile.TemporaryDirectory() as temp:
            first = SessionLog(temp)
            second = SessionLog(temp)
            self.assertNotEqual(first.path, second.path)
            first.write("only first")
            second.write("only second")
            first.close()
            second.close()
            self.assertEqual(first.path.read_text(encoding="utf-8").strip(),
                             "only first")
            self.assertEqual(second.path.read_text(encoding="utf-8").strip(),
                             "only second")

    def test_handler_error_is_reported_without_raising_into_qt(self):
        with tempfile.TemporaryDirectory() as temp:
            sink = SessionLog(temp)
            with patch.object(sink.handler, "shouldRollover",
                              side_effect=OSError("synthetic disk failure")):
                self.assertFalse(sink.write("diagnostic"))
            sink.close()


if __name__ == "__main__":
    unittest.main()
