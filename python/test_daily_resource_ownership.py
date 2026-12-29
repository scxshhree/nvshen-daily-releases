"""Daily Qt workers must not forward another connection's balances."""

from copy import deepcopy
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from PyQt5 import QtWidgets
import daily_runtime as DR
import gui_bridge as GB
import task_feature as TF
import task_runner as TR
from task_registry import RESOURCE_FIELDS, Task, TaskResult
import test_gui_resource_updates as RESOURCE
from test_gui_resource_updates import assets
import test_main_daily_entry as MAIN


class DailyResourceWorkerTests(unittest.TestCase):
    setUpClass = classmethod(RESOURCE.ResourceWorkerTests.setUpClass.__func__)
    setUp = RESOURCE.ResourceWorkerTests.setUp

    def run_daily(self, callback):
        worker = GB.GuiDailyWorker(self.bot, ["mail"], params={})
        resources, results = [], []
        worker.resources_ready.connect(resources.append)
        worker.done.connect(results.append)
        task = Task("actchain", "Fixture Daily", "fixture",
                    lambda bot, ctx: callback(worker, bot, ctx))
        with patch.object(TR, "build_tasks", return_value={"actchain": task}), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            worker.start()
            self.assertTrue(worker.wait(5000))
            self.app.processEvents()
        self.assertEqual(len(results), 1)
        return resources, results[0]["actchain"]

    def test_unchanged_daily_forwards_latest_wire_balance_without_a_query(self):
        def task(*args):
            self.client.frames.append((10302, assets(25)))
            return TaskResult(True, 1, "Fixture confirmed")
        resources, result = self.run_daily(task)
        self.assertTrue(result.ok)
        self.assertEqual(resources, [assets(25)])
        self.client.send.assert_not_called()
        self.client.pump.assert_not_called()

    def test_partial_failure_keeps_current_owned_balance_and_original_result(self):
        original = TaskResult(False, 1, "Fixture partially confirmed")
        def task(*args):
            self.client.frames.append((10302, assets(20)))
            return original
        resources, result = self.run_daily(task)
        self.assertIs(result, original)
        self.assertEqual(resources, [assets(20)])

    def test_stop_transport_socket_role_client_and_closed_sources_do_not_forward(self):
        for fault in ("stop", "transport", "socket", "role", "client", "closed"):
            self.setUp()
            def task(worker, bot, ctx):
                self.client.frames.append((10302, assets(50)))
                if fault == "stop":
                    worker.stop()
                elif fault == "transport":
                    self.client._transport_err = "fixture"
                elif fault == "socket":
                    self.client.sock = object()
                elif fault == "role":
                    bot.role["rid"] += 1
                elif fault == "closed":
                    self.client.sock = None
                else:
                    bot.cli = SimpleNamespace(sock=object(), frames=[(10302, assets(777))])
                return TaskResult(False, 1, "Fixture daily source changed")
            with self.subTest(fault=fault):
                resources, result = self.run_daily(task)
                self.assertEqual(resources, [])
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 1)
                self.client.send.assert_not_called()

    def test_malformed_latest_push_never_resurrects_old_balance_or_bot_cache(self):
        self.client.frames.append((10302, {"_dec_err": "fixture"}))
        resources, _ = self.run_daily(lambda *_: TaskResult(True, 0))
        self.assertEqual(resources, [])
        self.client.send.assert_not_called()

    def test_no_asset_push_never_initializes_resources_or_uses_bot_cache(self):
        self.client.frames = []
        resources, _ = self.run_daily(lambda *_: TaskResult(True, 0))
        self.assertEqual(resources, [])
        self.client.send.assert_not_called()
        self.client.pump.assert_not_called()

    def test_source_change_while_reading_assets_blocks_emission(self):
        def read(**kwargs):
            self.bot.role["rid"] += 1
            return assets(777)
        with patch.object(TF, "make_r", return_value=SimpleNamespace(assets=read)):
            resources, _ = self.run_daily(lambda *_: TaskResult(True, 1))
        self.assertEqual(resources, [])

    def test_source_change_even_after_outer_exception_never_publishes_new_role(self):
        def task(*args):
            self.bot.role["rid"] += 1
            self.client.frames.append((10302, assets(777)))
            raise RuntimeError("Fixture fault")
        resources, result = self.run_daily(task)
        self.assertEqual(resources, [])
        self.assertFalse(result.ok)


class DailyResourceMainTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    setUp = MAIN.MainDailyTests.setUp
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    connect_fixture = MAIN.MainDailyTests.connect_fixture
    spin = MAIN.MainDailyTests.spin

    def displayed_gold(self):
        label = dict(RESOURCE_FIELDS)["gold"]
        row = next(i for i in range(self.window.tbl_res.rowCount())
                   if self.window.tbl_res.item(i, 0).text() == label)
        return self.window.tbl_res.item(row, 1).text()

    def run_button(self, changed):
        self.bot.cli = SimpleNamespace(sock=object(), frames=[(10302, assets(10))],
                                       send=Mock(), pump=Mock(return_value=[]))
        self.connect_fixture()
        self.window._show_resources(assets(10))
        choices, params = self.window.checked_keys(), deepcopy(self.window.params)
        def daily(bot, **kwargs):
            bot.cli.frames.append((10302, assets(25)))
            if changed:
                bot.role["rid"] += 1
            return TaskResult(False, 1, "Fixture incomplete daily")
        with patch.object(DR, "run_daily_flow", side_effect=daily):
            self.window.btn_daily.click()
            self.spin(lambda: self.window._worker_mode is None)
        self.assertFalse(self.window._last_daily_result.ok)
        self.assertEqual(self.window._last_daily_result.done, 1)
        self.assertTrue(self.window.btn_daily.isEnabled())
        self.assertEqual(self.window.checked_keys(), choices)
        self.assertEqual(self.window.params, params)
        self.bot.cli.send.assert_not_called()

    def test_daily_button_never_shows_other_roles_balances(self):
        self.run_button(True)
        self.assertEqual(self.displayed_gold(), "10")

    def test_daily_button_keeps_confirmed_own_balance_even_if_other_work_failed(self):
        self.run_button(False)
        self.assertEqual(self.displayed_gold(), "25")


if __name__ == "__main__":
    unittest.main()
