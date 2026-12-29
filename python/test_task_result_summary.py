"""Visible result summaries must not count queries, previews or stops as actions."""

from copy import deepcopy
import unittest
from unittest.mock import patch

import task_runner as TR
from task_registry import (
    Task, TaskResult, task_result_counts, task_result_kind, task_result_summary)


class ResultSummaryTests(unittest.TestCase):
    def test_completed_ready_preview_failure_and_unexecuted_are_disjoint(self):
        results = {
            "mail": TaskResult(True, 2, "Two attachments"),
            "sign": TaskResult(True, 0, "Already claimed", idle=True),
            "online": TaskResult(True, 0, "Nothing ready"),
            "7goal": TaskResult(True, 0, "No active entry", skipped=True),
            "feat": TaskResult(False, 1, "One confirmed then failure"),
            "recruit": TaskResult(False, 0, "Stopped before task", skipped=True),
            "resources": TaskResult(True, 44, "Fields"),
            "bag": TaskResult(True, 503, "Kinds"),
        }
        self.assertEqual(task_result_counts(results), {
            "completed": 1, "ready": 2, "queried": 2,
            "skipped": 1, "failed": 1, "unexecuted": 1})
        self.assertEqual(task_result_summary(results),
                         "完成 1 / 就绪 2\n跳过 1 / 失败 1\n未执行 1 / 查询 2")
        self.assertEqual(sum(task_result_counts(results).values()), len(results))
        self.assertEqual(results["feat"].done, 1)
        self.assertEqual(results["resources"].done, 44)

    def test_two_skips_are_zero_completed_not_two_successes(self):
        results = {key: TaskResult(True, 0, "No entry", skipped=True)
                   for key in ("7goal", "7goallev")}
        self.assertIn("完成 0", task_result_summary(results))
        self.assertIn("跳过 2", task_result_summary(results))
        self.assertEqual(task_result_counts(results)["completed"], 0)

    def test_failed_query_never_counts_as_confirmed_query(self):
        for key in ("resources", "bag"):
            self.assertEqual(task_result_kind(key, TaskResult(False, 44)), "failed")
            self.assertEqual(task_result_kind(key, TaskResult(True, 0, skipped=True)), "skipped")
            self.assertEqual(task_result_kind(key, TaskResult(False, 0, skipped=True)), "unexecuted")

    def test_partial_failure_is_not_a_completed_task(self):
        result = TaskResult(False, 3, "Partial results", [{"confirmed": True}])
        self.assertEqual(task_result_kind("mail", result), "failed")
        self.assertEqual(result.done, 3)
        self.assertEqual(result.replies, [{"confirmed": True}])

    def test_idle_or_preview_with_positive_legacy_count_still_is_not_completed(self):
        self.assertEqual(task_result_kind("legacy", TaskResult(True, 10, idle=True)), "ready")
        self.assertEqual(task_result_kind("legacy", TaskResult(True, 10, skipped=True)), "skipped")

    def test_empty_batch_does_not_retain_previous_counts(self):
        self.assertEqual(set(task_result_counts({}).values()), {0})
        self.assertEqual(task_result_summary({}), "完成 0 / 就绪 0\n跳过 0 / 失败 0\n未执行 0 / 查询 0")

    def test_missing_result_is_a_failure_not_an_idle_confirmation(self):
        for value in (None, {}, object()):
            self.assertEqual(task_result_kind("mail", value), "failed")

    def test_cli_summary_does_not_sum_resource_fields_bag_kinds_and_rewards(self):
        logs = []
        tasks = {key: Task(key, key, "fixture", lambda bot, ctx, value=value: value)
                 for key, value in {
                     "resources": TaskResult(True, 44),
                     "bag": TaskResult(True, 503),
                     "mail": TaskResult(True, 2),
                     "sign": TaskResult(True, 0, idle=True),
                     "7goal": TaskResult(True, 0, skipped=True),
                 }.items()}
        runner = TR.Runner(object(), params={}, log=logs.append)
        with patch.object(runner, "ensure_alive", return_value=True):
            output = runner.run_all(tasks)
        self.assertEqual(len(output), 5)
        self.assertIn("完成 1 / 就绪 1", logs[-1])
        self.assertIn("跳过 1 / 失败 0", logs[-1])
        self.assertIn("查询 2", logs[-1])
        self.assertNotIn("549", logs[-1])
        self.assertNotIn("个有动作", logs[-1])


class MainResultSummaryTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def run_results(self, results, action="run"):
        self.connect_fixture()
        selection = self.window.checked_keys()
        options = deepcopy(self.window.params)
        observations = []
        self.window.task_batch_finished.connect(lambda mode, out: observations.append((mode, out)))
        catalog = {key: Task(key, self.window.tasks[key].name, "fixture",
                             lambda bot, ctx, result=result: result)
                   for key, result in results.items()}
        with patch.object(TR, "build_tasks", return_value=catalog):
            self.assertTrue(self.window._start_worker(list(results), action=action))
            self.spin(lambda: bool(observations))
        self.assertEqual(observations[-1][1], results)
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())
        self.assertEqual(self.window.checked_keys(), selection)
        self.assertEqual(self.window.params, options)
        self.bot.close.assert_not_called()

    def test_actual_worker_two_skips_show_zero_completed_and_full_frontend_name_tooltips(self):
        results = {key: TaskResult(True, 0, "Current activity not advertised", skipped=True)
                   for key in ("7goal", "7goallev")}
        self.run_results(results)
        self.assertEqual(self.window.lb_info.text(),
                         "完成 0 / 就绪 0\n跳过 2 / 失败 0\n未执行 0 / 查询 0")
        for row, key in enumerate(results):
            self.assertEqual(self.window.tb_stats.item(row, 0).toolTip(), self.window.tasks[key].name)
            self.assertEqual(self.window.tb_stats.item(row, 1).text(), "跳过")
            self.assertEqual(self.window.tb_stats.item(row, 1).toolTip(), results[key].detail)

    def test_resource_and_bag_refresh_are_queries_not_547_reward_actions(self):
        self.run_results({"resources": TaskResult(True, 44, "44 fields"),
                          "bag": TaskResult(True, 503, "503 item kinds")}, action="refresh")
        self.assertEqual(self.window.lb_info.text(),
                         "完成 0 / 就绪 0\n跳过 0 / 失败 0\n未执行 0 / 查询 2")
        for row in range(2):
            self.assertEqual(self.window.tb_stats.item(row, 1).text(), "已查询")
        for key in ("resources", "bag"):
            state = next(self.window.tables[cat].item(row, 3).text()
                         for cat in self.window.tables
                         for row in range(self.window.tables[cat].rowCount())
                         if self.window.tables[cat].item(row, 0).data(256) == key)
            self.assertIn("已查询", state)

    def test_partial_failure_and_idle_and_completed_have_separate_counts(self):
        self.run_results({"mail": TaskResult(False, 1, "One confirmed, second unknown"),
                          "sign": TaskResult(True, 0, "Already signed", idle=True),
                          "online": TaskResult(True, 2, "Two rewards confirmed")})
        self.assertEqual(self.window.lb_info.text(),
                         "完成 1 / 就绪 1\n跳过 0 / 失败 1\n未执行 0 / 查询 0")
        self.assertEqual([self.window.tb_stats.item(row, 1).text() for row in range(3)],
                         ["失败", "已就绪", "完成 2"])
        self.assertIn("second unknown", self.window.tb_stats.item(0, 1).toolTip())

    def test_empty_results_clear_old_statistics(self):
        self.window.tb_stats.setRowCount(1)
        self.window._display_worker_results("run", {})
        self.assertEqual(self.window.tb_stats.rowCount(), 0)
        self.assertEqual(self.window.lb_info.text(), task_result_summary({}))

    def test_result_detail_tooltip_redacts_password_and_token(self):
        self.window.ed_password.setText("fixture-secret-password")
        self.run_results({"mail": TaskResult(
            False, 0, "Error fixture-secret-password token=fixture-token")})
        detail = self.window.tb_stats.item(0, 1).toolTip()
        self.assertIn("Error", detail)
        self.assertNotIn("fixture-secret-password", detail)
        self.assertNotIn("fixture-token", detail)

    def test_actual_cooperative_stop_counts_remaining_as_unexecuted_not_failed_or_success(self):
        self.connect_fixture()
        entered, release = self.event(), self.event()
        def first(bot, ctx):
            entered.set()
            release.wait(4)
            return TaskResult(False, 1, "Stopped after one confirmation")
        tasks = {"mail": Task("mail", "郵件", "fixture", first),
                 "online": Task("online", "線上獎勵", "fixture",
                                lambda *args: self.fail("Remaining task must not execute"))}
        results = []
        self.window.task_batch_finished.connect(lambda mode, value: results.append(value))
        with patch.object(TR, "build_tasks", return_value=tasks):
            self.assertTrue(self.window._start_worker(list(tasks), action="run"))
            self.spin(entered.is_set)
            self.window.on_stop()
            self.assertFalse(self.window.btn_start.isEnabled())
            release.set()
            self.spin(lambda: bool(results))
        self.assertEqual(self.window.lb_info.text(),
                         "完成 0 / 就绪 0\n跳过 0 / 失败 1\n未执行 1 / 查询 0")
        self.assertEqual(results[0]["mail"].done, 1)
        self.assertEqual(self.window.tb_stats.item(1, 1).text(), "未执行")
        self.assertTrue(self.window.btn_start.isEnabled())
        self.bot.close.assert_not_called()

    def test_serial_batch_counts_are_disjoint_and_do_not_double_count_skips_as_failures(self):
        self.window._batch_queue = []
        with patch.object(self.window, "_next_batch"):
            self.window._display_worker_results("run", {
                "mail": TaskResult(True, 0, idle=True),
                "7goal": TaskResult(True, 0, skipped=True),
                "online": TaskResult(False, 0, skipped=True),
                "feat": TaskResult(False, 1)})
        self.assertEqual({key: self.window._batch_done[-1][key] for key in ("ok", "skip", "fail")},
                         {"ok": 1, "skip": 2, "fail": 1})
        self.assertIn("未执行 1", self.window.lb_info.text())


if __name__ == "__main__":
    unittest.main()
