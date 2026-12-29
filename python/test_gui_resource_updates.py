"""Ordinary Qt task workers forward only the latest owned-session asset push."""

from copy import deepcopy
import json
import os
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PyQt5 import QtWidgets

import gui_bridge as GB
import nvshen_bot as NB
import task_runner as TR
from task_registry import RESOURCE_FIELDS, Task, TaskResult


def assets(gold):
    return {"lev": 262, "coin": 123, "activity": 100, "energy": 2000, "gold": gold}


class ResourceWorkerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def setUp(self):
        self.codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        self.client = SimpleNamespace(
            sock=object(), frames=[(10302, assets(10))], codec=self.codec,
            send=Mock(), pump=Mock(return_value=[]))
        self.bot = SimpleNamespace(
            cli=self.client, codec=self.codec, assets=assets(999),
            role={"rid": 42, "srv_id": "fixture", "name": "fixture"})

    def run_worker(self, callback, keys=None):
        worker = GB.GuiTaskWorker(self.bot, keys or ["mail"], params={})
        resources, results = [], []
        worker.resources_ready.connect(resources.append)
        worker.done.connect(results.append)

        def run(bot, ctx):
            return callback(worker, bot, ctx)

        tasks = {key: Task(key, key, "fixture", run) for key in worker.keys}
        with patch.object(TR, "build_tasks", return_value=tasks), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            worker.start()
            self.assertTrue(worker.wait(5000))
            self.app.processEvents()
        self.assertEqual(len(results), 1)
        return resources, results[0]

    def test_normal_task_updates_from_latest_wire_push_without_resource_query(self):
        def run(worker, bot, ctx):
            value = self.codec.enc_fields(self.codec.recv["10302"], assets(25))
            self.client.frames.append((10302, value))
            return TaskResult(True, 1, "fixture earned reward")

        resources, results = self.run_worker(run)
        self.assertTrue(results["mail"].ok)
        self.assertEqual([value["gold"] for value in resources], [25])
        self.client.send.assert_not_called()
        self.client.pump.assert_not_called()

    def test_partial_failure_still_shows_independently_valid_resource_push(self):
        def run(worker, bot, ctx):
            self.client.frames.append((10302, assets(20)))
            return TaskResult(False, 1, "fixture partial work")

        resources, results = self.run_worker(run)
        self.assertFalse(results["mail"].ok)
        self.assertEqual(resources, [assets(20)])

    def test_malformed_latest_push_never_revives_old_frame_or_runner_cache(self):
        def run(worker, bot, ctx):
            ctx["resources"] = assets(9999)
            self.client.frames.append((10302, {"_dec_err": "fixture"}))
            return TaskResult(True, 0, "fixture")

        resources, _ = self.run_worker(run, ["resources"])
        self.assertEqual(resources, [])
        self.client.send.assert_not_called()

    def test_missing_push_never_sends_initialization_query_or_uses_bot_cache(self):
        self.client.frames = []
        resources, _ = self.run_worker(lambda *a: TaskResult(True, 0, "fixture"))
        self.assertEqual(resources, [])
        self.client.send.assert_not_called()
        self.client.pump.assert_not_called()

    def test_stop_transport_socket_role_and_client_changes_suppress_emission(self):
        for kind in ("stop", "transport", "socket", "role", "client", "closed"):
            self.setUp()

            def run(worker, bot, ctx):
                self.client.frames.append((10302, assets(50)))
                if kind == "stop":
                    worker.stop()
                elif kind == "transport":
                    self.client._transport_err = "fixture"
                elif kind == "socket":
                    self.client.sock = object()
                elif kind == "role":
                    bot.role["rid"] += 1
                elif kind == "closed":
                    self.client.sock = None
                else:
                    bot.cli = SimpleNamespace(sock=object(), frames=[(10302, assets(777))])
                return TaskResult(True, 1, "fixture")

            with self.subTest(kind=kind):
                resources, _ = self.run_worker(run)
                self.assertEqual(resources, [])

    def test_each_task_emits_current_balance_before_batch_done(self):
        def run(worker, bot, ctx):
            latest = self.client.frames[-1][1]["gold"]
            self.client.frames.append((10302, assets(latest + 5)))
            return TaskResult(True, 1, "fixture")

        resources, results = self.run_worker(run, ["mail", "sign"])
        self.assertEqual([value["gold"] for value in resources], [15, 20])
        self.assertEqual(set(results), {"mail", "sign"})


class ResourceMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_normal_main_worker_updates_visible_resources_and_preserves_selection(self):
        self.bot.cli = SimpleNamespace(
            sock=object(), frames=[(10302, assets(10))], send=Mock(),
            pump=Mock(return_value=[]))
        self.connect_fixture()
        choices, settings = self.window.checked_keys(), deepcopy(self.window.params)
        results = []
        self.window._show_resources(assets(10))
        self.window.task_batch_finished.connect(lambda mode, rows: results.append(rows))

        def run(bot, ctx):
            bot.cli.frames.append((10302, assets(25)))
            return TaskResult(True, 1, "fixture earned reward")

        task = Task("mail", "mail", "fixture", run)
        with patch.object(TR, "build_tasks", return_value={"mail": task}):
            self.assertTrue(self.window._start_worker(["mail"], action="run", params={}))
            self.spin(lambda: bool(results))
        self.assertTrue(results[0]["mail"].ok)
        label = dict(RESOURCE_FIELDS)["gold"]
        row = next(index for index in range(self.window.tbl_res.rowCount())
                   if self.window.tbl_res.item(index, 0).text() == label)
        self.assertEqual(self.window.tbl_res.item(row, 1).text(), "25")
        self.assertEqual(self.window.checked_keys(), choices)
        self.assertEqual(self.window.params, settings)
        self.assertFalse(self.window.worker.isRunning())
        self.bot.cli.send.assert_not_called()


if __name__ == "__main__":
    unittest.main()
