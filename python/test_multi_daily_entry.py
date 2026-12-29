"""Mixed-account short daily uses the normal registry and real Qt lifecycle."""

import copy
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from PyQt5 import QtCore, QtTest
import account_dialog as AD
import daily_runtime as DR
import multi_instance as MI
import offline_login3 as OL
import panel_window as PW
import task_runner as TR
from task_registry import Task, TaskResult
import test_main_daily_entry as MD


def result(ok=True, chests=None, pending=None):
    final = {"chests": [25, 50, 75, 100] if chests is None else chests,
             "pending": pending or [], "errors": [], "after": {}}
    return TaskResult(ok, 1, "Fixture daily", [{"finalization": final}])


def accounts():
    return [dict(MD.ACCOUNT), {
        "account": "fixture2", "password": "fixture-only", "channel": "gjx", "enabled": True,
        "primary_role": {"rid": 43, "srv_id": "fixture2", "name": "FixtureMain2"}}]


class DailyOutcomeTests(unittest.TestCase):
    def test_shared_outcome_distinguishes_pending_complete_error_and_stopped(self):
        self.assertEqual(DR.daily_outcome(result()), "complete")
        self.assertEqual(DR.daily_outcome(result(pending=[{"name": "快速作戰"}])), "pending")
        self.assertEqual(DR.daily_outcome(result(chests=[25, 50])), "pending")
        self.assertEqual(DR.daily_outcome(result(False)), "error")
        self.assertEqual(DR.daily_outcome(None), "error")
        self.assertEqual(DR.daily_outcome(result(False), stopped=True), "stopped")

    def test_missing_invalid_finalization_or_failed_rows_never_mean_complete(self):
        for final in (None, {}, [], "unverified"):
            value = TaskResult(True, 1, replies=[{"finalization": final}])
            self.assertEqual(DR.daily_outcome(value), "error")
        value = result()
        value.replies.insert(0, {"key": "festival", "ok": False})
        self.assertEqual(DR.daily_outcome(value), "error")
        value = result()
        value.replies[-1]["finalization"]["errors"] = ["Unconfirmed"]
        self.assertEqual(DR.daily_outcome(value), "error")


class MultiDailyRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.bots, self.logins = {}, {}
        def login(account, password, log, channel):
            row = next(row for row in accounts() if row["account"] == account)
            role = dict(row["primary_role"], lev=100)
            bot = SimpleNamespace(role=role, cli=object(), close=Mock())
            obj = SimpleNamespace(
                fetch_roles=Mock(return_value=[role]), connect=Mock(return_value=bot),
                _pending_cli=SimpleNamespace(close=Mock()), last_error="")
            self.bots[account], self.logins[account] = bot, obj
            return obj
        self.patches = [patch.object(OL, "OfflineLogin", side_effect=login),
                        patch.object(TR.Runner, "ensure_alive", return_value=True)]
        for item in self.patches:
            item.start()
        self.addCleanup(lambda: [item.stop() for item in reversed(self.patches)])

    def runner(self, **options):
        return MI.MultiRunner(accounts(), ["interstellar", "guildrace"],
                              retry=0, daily_mode=True, **options)

    def test_short_daily_runs_registered_actchain_with_isolated_safe_profiles(self):
        params = {"dispatch": {"stop_on_coin": True}, "arena": {"max_buy": 8}}
        runner = self.runner(params=params, dispatch_refresh_diamonds=True)
        observed = []
        def flow(bot, **kwargs):
            observed.append((bot.role["name"], copy.deepcopy(kwargs["params"]), kwargs["keys"]))
            kwargs["params"]["fixture_mutation"] = bot.role["name"]
            return result()
        with patch.object(DR, "run_daily_flow", side_effect=flow):
            for item in runner.insts:
                runner._run_one(item)
        self.assertEqual([name for name, _, _ in observed], ["FixtureMain", "FixtureMain2"])
        for _, options, keys in observed:
            self.assertEqual(keys, list(DR.SIMPLE_DAILY_FLOW))
            self.assertNotIn("fixture_mutation", options)
            self.assertEqual(options["arena"]["max_buy"], 0)
            self.assertEqual(options["dispatch"]["refresh_max"], 1000)
            self.assertFalse(options["dispatch"]["stop_on_coin"])
            self.assertTrue(options["endless2"]["daily_only"])
        self.assertEqual(params, {"dispatch": {"stop_on_coin": True}, "arena": {"max_buy": 8}})
        for item in runner.insts:
            self.assertTrue(item.daily["workflowOk"])
            self.assertEqual((item.cur, item.total), (len(DR.SIMPLE_DAILY_FLOW) + 1,) * 2)
            self.bots[item.account].close.assert_called_once()
            self.logins[item.account].fetch_roles.assert_called_once_with(item.primary_role["srv_id"])

    def test_outer_registry_denial_never_calls_daily_flow(self):
        runner = self.runner()
        with patch.object(TR.Runner, "run_task", return_value=TaskResult(False, 0, "Fixture denied")), \
                patch.object(DR, "run_daily_flow") as flow:
            runner._run_one(runner.insts[0])
        flow.assert_not_called()
        self.assertFalse(runner.insts[0].daily["finalized"])
        self.assertIn("失败", runner.insts[0].state)

    def test_four_chests_do_not_hide_pending_workflow_failure(self):
        runner = self.runner()
        pending = [{"id": 90020, "name": "派遣任務", "finish": 0, "progress": []}]
        with patch.object(DR, "run_daily_flow", return_value=result(False, pending=pending)):
            runner._run_one(runner.insts[0])
        instance = runner.insts[0]
        self.assertFalse(instance.daily["workflowOk"])
        self.assertEqual(instance.daily["pending"], pending)
        self.assertIn("流程失败", instance.state)
        self.assertEqual(instance.daily["outcome"], "error")
        self.assertIn("宝箱 4/4", instance.detail)

    def test_successful_flow_with_pending_objective_is_warning_not_complete(self):
        runner = self.runner()
        pending = [{"id": 90007, "name": "快速作戰", "finish": 0,
                    "progress": [{"value": 1, "target": 5}]}]
        with patch.object(DR, "run_daily_flow", return_value=result(pending=pending)):
            runner._run_one(runner.insts[0])
        item = runner.insts[0]
        self.assertTrue(item.daily["workflowOk"])
        self.assertEqual(item.daily["outcome"], "pending")
        self.assertIn("有待办", item.state)
        self.assertIn("快速作戰 1/5", item.daily["detail"])
        self.assertEqual(runner.summary()["ok"], 0)
        self.assertEqual(runner.summary()["part"], 1)

    def test_capped_reward_tail_is_named_pending_in_one_window_batch_results(self):
        runner = self.runner()
        value = result()
        value.replies.append({"key": "orderact", "name": "英靈戰令", "ok": True,
                              "done": 1, "phase": "daily_rewards", "remainingRewards": 2})
        with patch.object(DR, "run_daily_flow", return_value=value):
            runner._run_one(runner.insts[0])
        item = runner.insts[0]
        self.assertTrue(item.daily["workflowOk"])
        self.assertEqual(item.daily["outcome"], "pending")
        self.assertIn("有待办", item.state)
        self.assertIn("待办 1 项", item.detail)
        self.assertIn("英靈戰令 待领2项", item.daily["detail"])

    def test_missing_chest_is_pending_even_when_workflow_succeeded(self):
        runner = self.runner()
        with patch.object(DR, "run_daily_flow", return_value=result(chests=[25, 50])):
            runner._run_one(runner.insts[0])
        item = runner.insts[0]
        self.assertTrue(item.daily["workflowOk"])
        self.assertEqual(item.daily["outcome"], "pending")
        self.assertIn("宝箱 2/4", item.detail)

    def test_failed_child_row_overrides_successful_outer_workflow(self):
        runner = self.runner()
        value = result()
        value.replies.insert(0, {"key": "festival", "ok": False})
        with patch.object(DR, "run_daily_flow", return_value=value):
            runner._run_one(runner.insts[0])
        self.assertEqual(runner.insts[0].daily["outcome"], "error")
        self.assertIn("流程失败", runner.insts[0].state)

    def test_unverified_success_without_finalization_is_not_reported_complete(self):
        runner = self.runner()
        with patch.object(TR.Runner, "run_task", return_value=TaskResult(True, 1)):
            runner._run_one(runner.insts[0])
        self.assertFalse(runner.insts[0].daily["workflowOk"])
        self.assertIn("失败", runner.insts[0].state)

    def test_cooperative_stop_does_not_close_transport_mid_task(self):
        runner = self.runner()
        def flow(bot, **kwargs):
            runner.stop()
            self.assertTrue(kwargs["stop"]())
            bot.close.assert_not_called()
            return TaskResult(False, 0, "Stopped")
        with patch.object(DR, "run_daily_flow", side_effect=flow):
            runner._run_one(runner.insts[0])
        self.assertEqual(runner.insts[0].state, "已取消")
        self.bots["fixture"].close.assert_called_once()

    def test_stop_during_reward_tail_does_not_fill_batch_progress_after_finalization(self):
        events = []
        runner = self.runner(on_progress=lambda account, current, total:
                             events.append((current, total)))
        def flow(bot, **kwargs):
            kwargs["on_progress"]({"key": "mail", "state": "ok"})
            kwargs["on_progress"]({"key": "festival", "state": "pending"})
            runner.stop()
            return result(False)
        with patch.object(DR, "run_daily_flow", side_effect=flow):
            runner._run_one(runner.insts[0])
        instance = runner.insts[0]
        self.assertTrue(instance.daily["finalized"])
        self.assertFalse(instance.daily["workflowOk"])
        self.assertEqual(instance.state, "已取消")
        self.assertEqual(instance.daily["outcome"], "stopped")
        self.assertLess(instance.cur, instance.total)
        self.assertEqual(instance.cur, 1)
        self.assertTrue(all(current < total for current, total in events))
        self.bots["fixture"].close.assert_called_once()

    def test_failed_account_does_not_prevent_second_bound_main(self):
        runner = self.runner()
        def flow(bot, **kwargs):
            if bot.role["rid"] == 42:
                raise RuntimeError("Fixture failure")
            return result()
        with patch.object(DR, "run_daily_flow", side_effect=flow):
            for item in runner.insts:
                runner._run_one(item)
        self.assertFalse(runner.insts[0].daily["workflowOk"])
        self.assertTrue(runner.insts[1].daily["workflowOk"])
        self.assertEqual(runner._done, 2)

    def test_stage_progress_uses_frontend_name_and_completes_finalization_stage(self):
        events, statuses = [], []
        runner = self.runner(on_progress=lambda account, i, n: events.append((account, i, n)),
                             on_status=lambda account, state, detail: statuses.append(detail))
        def flow(bot, **kwargs):
            kwargs["on_progress"]({"key": "mail", "state": "running"})
            kwargs["on_progress"]({"key": "mail", "state": "ok"})
            return result()
        with patch.object(DR, "run_daily_flow", side_effect=flow):
            runner._run_one(runner.insts[0])
        total = len(DR.SIMPLE_DAILY_FLOW) + 1
        self.assertEqual(events[0], ("fixture", 0, total))
        self.assertEqual(events[-1], ("fixture", total, total))
        self.assertIn("郵件", statuses)

    def test_unchecked_diamond_refresh_respects_zero_saved_budget(self):
        runner = self.runner(params={"dispatch": {"refresh_max": 0, "stop_on_coin": True}},
                             dispatch_refresh_diamonds=False)
        self.assertEqual(runner.params["dispatch"]["refresh_max"], 0)
        self.assertTrue(runner.params["dispatch"]["stop_on_coin"])

    def test_manual_selected_mode_is_unchanged_and_has_no_short_profile(self):
        runner = MI.MultiRunner(accounts()[:1], ["mail"], retry=0)
        task = Task("mail", "郵件", "fixture", lambda bot, ctx: TaskResult(True, 1))
        with patch.object(TR, "build_tasks", return_value={"mail": task}):
            runner._run_one(runner.insts[0])
        self.assertIsNone(runner.insts[0].daily)
        self.assertEqual(runner.insts[0].ok, 1)


class MainMultiDailyTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        MD.MainDailyTests.setUpClass.__func__(cls)

    setUp = MD.MainDailyTests.setUp
    spin = MD.MainDailyTests.spin
    event = MD.MainDailyTests.event

    def cleanup_window(self):
        for event in self.events:
            event.set()
        worker = self.window.multi_worker
        if worker is not None:
            worker.stop()
            worker.wait(6000)
            self.app.processEvents()
        MD.MainDailyTests.cleanup_window(self)

    def fixture(self, flow=None):
        rows = accounts()
        self.bots = {}
        def login(account, password, log, channel):
            row = next(row for row in rows if row["account"] == account)
            bot = SimpleNamespace(role=dict(row["primary_role"], lev=100), cli=object(), close=Mock())
            self.bots[account] = bot
            return SimpleNamespace(
                fetch_roles=lambda *args: [bot.role], connect=lambda *args: bot,
                _pending_cli=SimpleNamespace(close=Mock()), last_error="")
        from contextlib import ExitStack
        stack = ExitStack()
        stack.enter_context(patch.object(AD, "load_accounts", return_value=rows))
        stack.enter_context(patch.object(OL, "OfflineLogin", side_effect=login))
        stack.enter_context(patch.object(DR, "run_daily_flow", side_effect=flow or (lambda *a, **kw: result())))
        self.addCleanup(stack.close)
        return stack

    def test_home_batch_button_runs_all_bound_mains_and_preserves_choices_and_settings(self):
        self.fixture()
        before, params = self.window.checked_keys(), copy.deepcopy(self.window.params)
        done = QtTest.QSignalSpy(self.window.multi_batch_finished)
        self.window.btn_daily_batch.click()
        self.assertTrue(self.window._operation_active())
        self.assertFalse(self.window.btn_daily_batch.isEnabled())
        self.assertIs(self.window.tabs.currentWidget(), self.window.multi_tab)
        self.spin(lambda: len(done) == 1)
        self.assertEqual(len(self.window._last_multi_results), 2)
        self.assertEqual(self.window.checked_keys(), before)
        self.assertEqual(self.window.params, params)
        MD.GUI.save_choices.assert_not_called()
        for row in range(2):
            self.assertIn("FixtureMain", self.window.tb_multi.item(row, 0).text())
            self.assertEqual(self.window.tb_multi.cellWidget(row, 6).value(), len(DR.SIMPLE_DAILY_FLOW) + 1)
        self.assertTrue(self.window.btn_daily_batch.isEnabled())
        self.assertFalse(self.window.multi_worker.isRunning())

    def test_twelve_accounts_share_one_main_window_with_three_active_workers(self):
        import sys
        rows = [dict(accounts()[0], account=f"fixture-{i}",
                     primary_role={"rid": 100 + i, "srv_id": f"fixture-{i}", "name": f"Main-{i}"})
                for i in range(12)]
        entered, release = self.event(), self.event()
        lock, running, peak = threading.Lock(), set(), [0]

        def flow(bot, **kwargs):
            with lock:
                running.add(bot.role["rid"])
                peak[0] = max(peak[0], len(running))
                if len(running) == 3:
                    entered.set()
            release.wait(5)
            with lock:
                running.remove(bot.role["rid"])
            return result()

        with patch.object(sys.modules[__name__], "accounts", return_value=rows):
            self.fixture(flow)
        self.window.sp_conc.setValue(3)
        self.window.btn_daily_batch.click()
        self.spin(entered.is_set)
        self.assertEqual(len(self.window.multi_rows), 12)
        self.assertEqual(peak[0], 3)
        self.assertEqual(sum(isinstance(w, MD.GUI.MainWindow) for w in self.app.topLevelWidgets()), 1)
        release.set()
        self.spin(lambda: not self.window._multi_active)
        self.assertEqual(len(self.window._last_multi_results), 12)
        self.assertEqual(peak[0], 3)
        self.assertTrue(all(row["state"].endswith("完成") for row in self.window._last_multi_results.values()))

    def test_batch_row_summary_and_tooltip_distinguish_pending_from_complete(self):
        pending = [{"id": 90007, "name": "快速作戰", "finish": 0,
                    "progress": [{"value": 1, "target": 5}]}]
        self.fixture(lambda bot, **kw: result(pending=pending if bot.role["rid"] == 42 else []))
        self.window.btn_daily_batch.click()
        self.spin(lambda: not self.window._multi_active)
        for account, expected in (("fixture", "pending"), ("fixture2", "complete")):
            row = self.window.multi_rows[account]
            bar = self.window.tb_multi.cellWidget(row, 6)
            self.assertEqual(bar.property("outcome"), expected)
            self.assertEqual(bar.format(), "流程 %v / %m")
            self.assertEqual(bar.maximum(), len(DR.SIMPLE_DAILY_FLOW) + 1)
            if expected == "pending":
                self.assertIn("快速作戰 1/5", bar.toolTip())
                self.assertIn("快速作戰 1/5", self.window.tb_multi.item(row, 5).toolTip())
                self.assertIn("有待办", self.window.tb_multi.item(row, 3).text())
        self.assertIn("完成 1 / 待检查 1", self.window.lb_multi_sum.text())

    def test_twelve_account_workers_can_run_together_in_one_main_window(self):
        import sys
        rows = [dict(accounts()[0], account=f"fixture-{i}",
                     primary_role={"rid": 100 + i, "srv_id": f"fixture-{i}", "name": f"Main-{i}"})
                for i in range(12)]
        entered, release = self.event(), self.event()
        lock, active, peak = threading.Lock(), set(), [0]

        def flow(bot, **kwargs):
            with lock:
                active.add(bot.role["rid"])
                peak[0] = max(peak[0], len(active))
                if len(active) == 12:
                    entered.set()
            release.wait(5)
            with lock:
                active.remove(bot.role["rid"])
            return result()

        with patch.object(sys.modules[__name__], "accounts", return_value=rows):
            self.fixture(flow)
        self.assertEqual(self.window.sp_conc.maximum(), 12)
        self.window.sp_conc.setValue(12)
        self.window.btn_daily_batch.click()
        self.spin(entered.is_set)
        self.assertEqual(peak[0], 12)
        self.assertEqual(sum(isinstance(w, MD.GUI.MainWindow) for w in self.app.topLevelWidgets()), 1)
        release.set()
        self.spin(lambda: not self.window._multi_active)
        self.assertEqual(len(self.window._last_multi_results), 12)

    def test_batch_initial_range_uses_actual_profile_instead_of_old_eighteen(self):
        entered, release = self.event(), self.event()

        def flow(bot, **kwargs):
            entered.set()
            release.wait(4)
            return result()

        self.fixture(flow)
        self.window.btn_daily_batch.click()
        self.spin(entered.is_set)
        for row in self.window.multi_rows.values():
            bar = self.window.tb_multi.cellWidget(row, 6)
            self.assertEqual(bar.maximum(), len(DR.SIMPLE_DAILY_FLOW) + 1)
            self.assertEqual(bar.property("outcome"), "running")
        release.set()
        self.spin(lambda: not self.window._multi_active)

    def test_existing_borrowed_main_connection_is_released_before_any_batch_login(self):
        self.fixture()
        self.window.bot = self.bot
        self.window._connected_account = ("fixture", "h365")
        with patch.object(PW, "PANEL_SPECS", []), \
                patch.object(PW, "make_reader", return_value=object()):
            self.window.on_game_panels()
            data = self.window._panel_win
            original_start = MI.MultiWorker.start
            def start(worker):
                self.bot.close.assert_called_once()
                self.assertIsNone(data._bot)
                self.assertIsNone(self.window.bot)
                return original_start(worker)
            with patch.object(MI.MultiWorker, "start", start):
                self.window.btn_daily_batch.click()
                self.spin(lambda: not self.window._multi_active)
        self.assertIsNone(self.window._connected_account)
        self.assertFalse(self.window.btn_connect.isEnabled())

    def test_all_done_signal_does_not_unlock_controls_until_real_thread_exit(self):
        release, emitted = self.event(), self.event()
        def run(worker):
            worker.all_done.emit({})
            emitted.set()
            release.wait(5)
        with patch.object(MI.MultiWorker, "run", run):
            self.window.btn_daily_batch.click()
            self.spin(emitted.is_set)
            self.spin(lambda: self.window._pending_multi_results is not None)
            self.assertTrue(self.window._multi_active)
            self.assertTrue(self.window._operation_active())
            self.assertFalse(self.window.btn_daily.isEnabled())
            release.set()
            self.spin(lambda: not self.window._multi_active)
        self.assertTrue(self.window.btn_daily.isEnabled())

    def test_home_stop_reaches_batch_and_blocks_other_actions_until_finish(self):
        release, entered = self.event(), self.event()
        def flow(bot, **kwargs):
            entered.set()
            release.wait(5)
            self.assertTrue(kwargs["stop"]())
            bot.close.assert_not_called()
            return TaskResult(False, 0, "Stopped")
        self.fixture(flow)
        self.window.btn_daily_batch.click()
        self.spin(entered.is_set)
        self.window.btn_daily_stop.click()
        self.assertTrue(self.window.multi_worker.mr._stop.is_set())
        self.assertFalse(self.window.btn_daily_batch.isEnabled())
        self.assertTrue(self.window._operation_active())
        release.set()
        self.spin(lambda: not self.window._multi_active)
        self.assertTrue(all(row["state"] == "已取消"
                            for row in self.window._last_multi_results.values()))
        self.assertTrue(all(self.window.tb_multi.cellWidget(row, 6).property("outcome") == "stopped"
                            for row in self.window.multi_rows.values()))

    def test_batch_close_waits_cooperatively_and_does_not_terminate(self):
        release, entered = self.event(), self.event()
        self.window.show()
        def flow(bot, **kwargs):
            entered.set()
            release.wait(5)
            return result()
        self.fixture(flow)
        self.window.btn_daily_batch.click()
        self.spin(entered.is_set)
        with patch.object(QtCore.QThread, "terminate") as terminate:
            self.assertFalse(self.window.close())
            self.assertTrue(self.window.isVisible())
            release.set()
            self.spin(lambda: not self.window.isVisible())
            terminate.assert_not_called()

    def test_constructor_failure_does_not_drop_existing_session_or_leave_busy(self):
        self.window.bot = self.bot
        with patch.object(MI, "MultiWorker", side_effect=RuntimeError("Fixture failure")):
            self.window.btn_daily_batch.click()
        self.assertFalse(self.window._operation_active())
        self.assertIs(self.window.bot, self.bot)
        self.bot.close.assert_not_called()

    def test_native_thread_start_failure_restores_controls(self):
        with patch.object(MI.MultiWorker, "start", side_effect=RuntimeError("Fixture failure")):
            self.window.btn_daily_batch.click()
        self.assertFalse(self.window._operation_active())
        self.assertTrue(self.window.btn_daily_batch.isEnabled())
        self.assertFalse(self.window.btn_multi_stop.isEnabled())


if __name__ == "__main__":
    unittest.main()
