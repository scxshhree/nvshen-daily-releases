"""Local multi-account scheduling and cancellation checks; never logs in."""

from types import SimpleNamespace
import threading
import unittest
from unittest.mock import Mock, patch

import multi_instance as MI
import offline_login3 as OL
import task_runner as TR
from task_registry import Task, TaskResult


class MultiRuntimeTests(unittest.TestCase):
    def test_concurrency_twelve_is_supported_and_bounded(self):
        self.assertEqual(MI.MultiRunner([], [], concurrency=12).concurrency, 12)
        self.assertEqual(MI.MultiRunner([], [], concurrency=13).concurrency, 12)
        self.assertEqual(MI.MultiRunner([], [], concurrency=-1).concurrency, 1)
        self.assertEqual(MI.MultiRunner([], []).concurrency, 12)

    def make_runner(self, keys):
        self.logs = []
        runner = MI.MultiRunner(
            [{"account": "synthetic", "password": "synthetic"}],
            keys, params={}, retry=0, on_log=lambda account, line: self.logs.append(line))
        self.bot = SimpleNamespace(cli=object(), close=Mock())
        self.pending = SimpleNamespace(close=Mock())
        self.login = SimpleNamespace(
            fetch_roles=Mock(return_value=[{
                "rid": 1, "srv_id": "synthetic", "name": "synthetic", "lev": 1}]),
            connect=Mock(return_value=self.bot), _pending_cli=self.pending,
            last_error="")
        return runner

    def run_one(self, runner, tasks):
        with patch.object(OL, "OfflineLogin", return_value=self.login), \
                patch.object(TR, "build_tasks", return_value=tasks), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            runner._run_one(runner.insts[0])
        return runner.insts[0]

    def test_unknown_task_is_retained_in_planned_total_and_failure_count(self):
        runner = self.make_runner(["missing", "known"])
        task = Task("known", "known", "fixture",
                    lambda bot, ctx: TaskResult(True, 0, idle=True))
        instance = self.run_one(runner, {"known": task})
        self.assertEqual(instance.total, 2)
        self.assertEqual((instance.ok, instance.fail), (1, 1))
        self.assertIn("部分失败", instance.state)
        self.assertFalse(any("全部完成" in line for line in self.logs))
        self.bot.close.assert_called_once()
        self.pending.close.assert_called_once()

    def test_stop_callback_reaches_nested_task_and_remaining_tasks_are_unsent(self):
        runner = self.make_runner(["first", "second"])
        ran = []

        def first(bot, ctx):
            ran.append("first")
            self.assertFalse(ctx["stop"]())
            runner.stop()
            self.assertTrue(ctx["stop"]())
            return TaskResult(False, 0, "stopped")

        tasks = {
            "first": Task("first", "first", "fixture", first),
            "second": Task("second", "second", "fixture",
                           lambda *args: ran.append("second"))}
        instance = self.run_one(runner, tasks)
        self.assertEqual(ran, ["first"])
        self.assertEqual(instance.total, 2)
        self.assertEqual(instance.skip, 1)
        self.assertEqual(instance.state, "已取消")

    def test_stopping_last_task_does_not_report_completed(self):
        runner = self.make_runner(["only"])

        def execute(bot, ctx):
            runner.stop()
            return TaskResult(False, 0, "stopped")

        task = Task("only", "only", "fixture", execute)
        instance = self.run_one(runner, {"only": task})
        self.assertEqual(instance.state, "已取消")

    def test_cancel_during_role_fetch_closes_pending_gateway_without_entering(self):
        runner = self.make_runner(["known"])

        def fetch():
            runner.stop()
            return [{"rid": 1, "srv_id": "synthetic", "name": "synthetic", "lev": 1}]

        self.login.fetch_roles.side_effect = fetch
        instance = self.run_one(runner, {})
        self.assertEqual(instance.state, "已取消")
        self.login.connect.assert_not_called()
        self.pending.close.assert_called_once()

    def test_failed_entry_reports_actual_diagnostic_and_closes_gateway(self):
        runner = self.make_runner(["known"])
        self.login.connect.return_value = None
        self.login.last_error = "no fresh assets"
        instance = self.run_one(runner, {})
        self.assertEqual(instance.detail, "no fresh assets")
        self.pending.close.assert_called_once()
        self.bot.close.assert_not_called()

    def test_all_failed_tasks_never_emit_a_successful_finish_log(self):
        runner = self.make_runner(["known"])
        task = Task("known", "known", "fixture",
                    lambda bot, ctx: TaskResult(False, 0, "synthetic refusal"))
        instance = self.run_one(runner, {"known": task})
        self.assertIn("全失败", instance.state)
        self.assertFalse(any("全部完成" in line for line in self.logs))

    def test_cancelled_runner_does_not_start_reconnection_or_task(self):
        runner = TR.Runner(object(), params={}, log=lambda text: None)
        runner.ctx["stop"] = lambda: True
        task = Task("fixture", "fixture", "fixture", Mock())
        with patch.object(runner, "ensure_alive") as alive:
            result = runner.run_task(task)
        self.assertFalse(result.ok)
        alive.assert_not_called()
        task.run.assert_not_called()

    def test_reconnect_backoff_is_cancellable_without_another_login(self):
        login = SimpleNamespace(fetch_roles=Mock(return_value=[]), connect=Mock())
        bot = SimpleNamespace(cli=SimpleNamespace(close=Mock()), ol=login,
                              role={"rid": 1, "srv_id": "synthetic"})
        runner = TR.Runner(bot, params={}, log=lambda text: None)
        stopped = []
        runner.ctx["stop"] = lambda: bool(stopped)
        with patch.object(TR.time, "sleep", side_effect=lambda seconds: stopped.append(True)):
            self.assertFalse(runner._do_reconnect("fixture"))
        login.fetch_roles.assert_called_once()
        login.connect.assert_not_called()


class MultiLaunchTests(unittest.TestCase):
    def runner(self, concurrency=12, rows=None):
        return MI.MultiRunner(
            rows if rows is not None else [
                {"account": f"fixture-{index}", "password": "fixture-only"} for index in range(12)],
            ["fixture"], params={}, retry=0, concurrency=concurrency)

    def test_twelve_workers_are_launched_without_a_fixed_inter_account_wait(self):
        runner, barrier = self.runner(), threading.Barrier(12)
        entered, errors, lock = set(), [], threading.Lock()

        def execute(instance):
            try:
                with lock:
                    entered.add(instance.account)
                barrier.wait(3)
            except Exception as error:
                errors.append(type(error).__name__)

        runner._run_one = execute
        with patch.object(runner._stop, "wait", return_value=False) as wait:
            results = runner.run()
        wait.assert_not_called()
        self.assertEqual(errors, [])
        self.assertEqual(len(entered), 12)
        self.assertEqual(set(results), entered)

    def test_semaphore_still_bounds_all_queued_accounts_until_workers_finish(self):
        for concurrency in (1, 3, 12):
            runner = self.runner(concurrency)
            ready, release = threading.Event(), threading.Event()
            active, finished, peak, lock = set(), set(), [0], threading.Lock()

            def execute(instance):
                with lock:
                    active.add(instance.account)
                    peak[0] = max(peak[0], len(active))
                    if len(active) == concurrency:
                        ready.set()
                release.wait(4)
                with lock:
                    active.remove(instance.account)
                    finished.add(instance.account)

            runner._run_one = execute
            driver = threading.Thread(target=runner.run)
            driver.start()
            try:
                self.assertTrue(ready.wait(3))
                with lock:
                    self.assertEqual(len(active), concurrency)
                    self.assertEqual(peak[0], concurrency)
            finally:
                release.set()
                driver.join(5)
            self.assertFalse(driver.is_alive())
            self.assertEqual(finished, {instance.account for instance in runner.insts})
            self.assertEqual(active, set())
            self.assertEqual(peak[0], concurrency)

    def test_pre_cancelled_batch_never_constructs_a_login_and_all_workers_finish(self):
        runner = self.runner()
        runner.stop()
        with patch.object(OL, "OfflineLogin") as login:
            results = runner.run()
        login.assert_not_called()
        self.assertEqual(len(results), 12)
        self.assertTrue(all(row["state"] == "已取消" for row in results.values()))
        self.assertEqual(runner.summary()["done"], 12)

    def test_cancel_in_first_task_does_not_login_queued_accounts(self):
        runner = self.runner(concurrency=1)
        bot = SimpleNamespace(cli=object(), close=Mock())
        login = SimpleNamespace(
            fetch_roles=Mock(return_value=[
                {"rid": 1, "srv_id": "fixture", "name": "FixtureMain", "lev": 100}]),
            connect=Mock(return_value=bot), _pending_cli=None)

        def execute(bot, context):
            runner.stop()
            return TaskResult(True, 0, idle=True)

        with patch.object(OL, "OfflineLogin", return_value=login) as factory, \
                patch.object(TR, "build_tasks", return_value={
                    "fixture": Task("fixture", "Fixture", "fixture", execute)}), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            results = runner.run()
        factory.assert_called_once()
        login.fetch_roles.assert_called_once()
        login.connect.assert_called_once()
        bot.close.assert_called_once()
        self.assertTrue(all(row["state"] == "已取消" for row in results.values()))
        self.assertEqual(runner.summary()["done"], 12)

    def test_duplicate_account_is_never_launched_twice(self):
        runner = self.runner(rows=[
            {"account": "fixture-a", "password": "fixture-only"},
            {"account": " fixture-a ", "password": "fixture-only"},
            {"account": "fixture-b", "password": "fixture-only"}])
        calls = []
        runner._run_one = lambda instance: calls.append(instance.account)
        results = runner.run()
        self.assertCountEqual(calls, ["fixture-a", "fixture-b"])
        self.assertEqual(len(results), 2)

    def test_one_real_worker_login_failure_does_not_block_other_eleven_workers(self):
        runner, bots = self.runner(), []

        def login(account, *args, **kwargs):
            if account == "fixture-0":
                raise OSError("Fixture login failure")
            bot = SimpleNamespace(cli=object(), close=Mock())
            bots.append(bot)
            return SimpleNamespace(
                fetch_roles=Mock(return_value=[
                    {"rid": 1, "srv_id": "fixture", "name": "FixtureMain", "lev": 100}]),
                connect=Mock(return_value=bot), _pending_cli=None)

        with patch.object(OL, "OfflineLogin", side_effect=login), \
                patch.object(TR, "build_tasks", return_value={
                    "fixture": Task("fixture", "Fixture", "fixture",
                                    lambda *_: TaskResult(True, 0, idle=True))}), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            results = runner.run()
        self.assertIn("异常", results["fixture-0"]["state"])
        self.assertEqual(sum(row["fail"] for row in results.values()), 1)
        self.assertTrue(all(row["state"].endswith("完成") for key, row in results.items()
                            if key != "fixture-0"))
        self.assertEqual(runner.summary()["done"], 12)
        for bot in bots:
            bot.close.assert_called_once()


if __name__ == "__main__":
    unittest.main()
