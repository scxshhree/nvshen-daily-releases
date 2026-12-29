"""Selected-task batches preserve manual work and individual task outcomes."""

from copy import deepcopy
from types import SimpleNamespace
import threading
import unittest
from unittest.mock import Mock, patch

import account_dialog as AD
import activity_cadence as AC
import activity_categories_runtime as C
import multi_instance as MI
import offline_login3 as OL
import task_feature as TF
import task_runner as TR
from task_registry import Task, TaskResult
import test_activity_categories as CAT
import test_manual_activity as MANUAL
import test_multi_daily_entry as DAILY
import test_multi_runtime as MULTI
from query_runtime import QueryReader, QueryStopped


class BatchResultTests(unittest.TestCase):
    make_runner = MULTI.MultiRuntimeTests.make_runner
    run_one = MULTI.MultiRuntimeTests.run_one

    def run_results(self, values):
        runner = self.make_runner(list(values))
        tasks = {key: Task(key, "Fixture " + key, "fixture",
                           lambda bot, ctx, result=value: result)
                 for key, value in values.items()}
        return runner, self.run_one(runner, tasks)

    def test_manual_only_is_neither_failure_nor_completed_account(self):
        runner, item = self.run_results({"act_weekly": TaskResult(False, 0, "Choose partner", manual=True)})
        self.assertEqual((item.ok, item.skip, item.fail, item.manual), (0, 0, 0, 1))
        self.assertIn("待手动", item.state)
        self.assertIn("Fixture act_weekly", item.detail)
        self.assertIn("Choose partner", item.detail)
        self.assertFalse(item.state.endswith("完成"))
        self.assertEqual(runner.summary()["ok"], 0)
        self.assertEqual(runner.summary()["part"], 1)
        row = item.results["act_weekly"]
        self.assertEqual((row["kind"], row["done"], row["manual"], row["ok"]),
                         ("manual", 0, True, False))

    def test_partial_rewards_are_retained_without_crediting_manual_task_or_account(self):
        _, item = self.run_results({
            "act_weekly": TaskResult(False, 2, "Two confirmed; choose partner", manual=True),
            "mail": TaskResult(True, 3, "Three attachments"),
        })
        self.assertEqual((item.ok, item.fail, item.manual), (1, 0, 1))
        self.assertEqual(item.results["act_weekly"]["done"], 2)
        self.assertEqual(item.results["mail"]["done"], 3)
        self.assertIn("待手动", item.state)
        self.assertNotIn("全失败", item.state)

    def test_real_error_and_manual_work_remain_separate_with_both_reasons(self):
        _, item = self.run_results({
            "act_weekly": TaskResult(False, 0, "Choose partner", manual=True),
            "act_perm": TaskResult(False, 1, "Missing end-time reply"),
        })
        self.assertEqual((item.ok, item.fail, item.manual), (0, 1, 1))
        self.assertIn("部分失败", item.state)
        self.assertIn("Choose partner", item.detail)
        self.assertIn("Missing end-time reply", item.detail)
        self.assertEqual(item.results["act_perm"]["kind"], "failed")
        self.assertEqual(item.results["act_perm"]["done"], 1)

    def test_preview_and_stopped_tasks_do_not_turn_into_manual_or_completed(self):
        _, item = self.run_results({
            "preview": TaskResult(True, 0, "Preview", skipped=True),
            "stopped": TaskResult(False, 0, "Stopped", skipped=True),
        })
        self.assertEqual(item.manual, 0)
        self.assertEqual(item.results["preview"]["kind"], "skipped")
        self.assertEqual(item.results["stopped"]["kind"], "unexecuted")
        self.assertFalse(item.results["stopped"]["ok"])
        self.assertFalse(item.state.endswith("完成"))
        self.assertIn("未执行", item.state)

    def test_all_previews_do_not_claim_the_account_completed_execution(self):
        _, item = self.run_results({"preview": TaskResult(True, 0, "Preview", skipped=True)})
        self.assertEqual((item.ok, item.skip, item.fail, item.manual), (0, 1, 0, 0))
        self.assertFalse(item.state.endswith("完成"))
        self.assertIn("跳过", item.state)

    def test_unknown_task_and_cancelled_remainder_are_retained_without_running(self):
        runner = self.make_runner(["missing", "first", "never"])

        def first(bot, ctx):
            runner.stop()
            return TaskResult(False, 0, "Stopped in task")

        tasks = {"first": Task("first", "First", "fixture", first),
                 "never": Task("never", "Never", "fixture", Mock())}
        item = self.run_one(runner, tasks)
        self.assertEqual(set(item.results), {"missing", "first", "never"})
        self.assertEqual(item.results["missing"]["kind"], "failed")
        self.assertEqual(item.results["never"]["kind"], "unexecuted")
        tasks["never"].run.assert_not_called()
        self.assertEqual(item.state, "已取消")

    def test_twelve_actual_workers_keep_results_and_manual_counts_isolated(self):
        accounts = [{"account": "fixture-" + str(index), "password": "fixture"} for index in range(12)]
        runner = MI.MultiRunner(accounts, ["fixture"], retry=0, concurrency=12)
        barrier = threading.Barrier(12)
        bots = []

        def login(account, *args, **kwargs):
            index = int(account.rsplit("-", 1)[-1])
            role = {"rid": index + 1, "srv_id": "fixture", "name": account, "lev": 100}
            bot = SimpleNamespace(cli=object(), role=role, close=Mock())
            bots.append(bot)
            return SimpleNamespace(fetch_roles=lambda: [role], connect=lambda value: bot,
                                   _pending_cli=None)

        def execute(bot, ctx):
            barrier.wait(5)
            manual = bot.role["rid"] % 2 == 1
            return TaskResult(not manual, bot.role["rid"], bot.role["name"], manual=manual)

        with patch.object(OL, "OfflineLogin", side_effect=login), \
                patch.object(TR.Runner, "ensure_alive", return_value=True), \
                patch.object(TR, "build_tasks", return_value={
                    "fixture": Task("fixture", "Fixture", "fixture", execute)}):
            results = runner.run()
        self.assertEqual(len(results), 12)
        for index, account in enumerate(accounts):
            row = results[account["account"]]
            self.assertEqual(row["manual"], int(index % 2 == 0))
            self.assertEqual(row["fail"], 0)
            self.assertEqual(row["taskResults"]["fixture"]["done"], index + 1)
            self.assertEqual(row["taskResults"]["fixture"]["detail"], account["account"])
        results["fixture-0"]["taskResults"]["fixture"]["detail"] = "Changed returned snapshot"
        self.assertNotEqual(runner.insts[0].results["fixture"]["detail"], "Changed returned snapshot")
        for bot in bots:
            bot.close.assert_called_once()

    def test_category_facade_preserves_the_existing_reader_minimum_gap(self):
        game = CAT.CategoryGame()
        game.reader.MIN_GAP = .6
        game.reader._last_send = 100.0
        now, sent = [100.0], []
        native = game.client.send

        def send(command, body):
            sent.append(now[0])
            return native(command, body)

        facade = C._LoggedCategoryClient(QueryReader(game.reader), [])
        with patch.object(TF.time, "time", side_effect=lambda: now[0]), \
                patch.object(TF.time, "sleep", side_effect=lambda delay: now.__setitem__(0, now[0] + delay)), \
                patch.object(game.client, "send", side_effect=send):
            facade.send(16601, {})
            facade.pump(seconds=0)
            facade.send(16602, {})
        self.assertAlmostEqual(sent[0], 100.6)
        self.assertAlmostEqual(sent[1], 101.2)

    def test_stop_during_existing_pacing_does_not_send_or_invent_a_query_record(self):
        game = CAT.CategoryGame()
        stopped = [False]
        records = []
        facade = C._LoggedCategoryClient(QueryReader(game.reader, lambda: stopped[0]), records)
        with patch.object(game.reader, "_pace", side_effect=lambda: stopped.__setitem__(0, True)):
            with self.assertRaises(QueryStopped):
                facade.send(16601, {})
        self.assertEqual(game.client.sent, [])
        self.assertEqual(records, [])


class MainBatchResultTests(unittest.TestCase):
    setUpClass = classmethod(DAILY.MainMultiDailyTests.setUpClass.__func__)
    setUp = DAILY.MainMultiDailyTests.setUp
    cleanup_window = DAILY.MainMultiDailyTests.cleanup_window
    spin = DAILY.MainMultiDailyTests.spin
    event = DAILY.MainMultiDailyTests.event

    def test_batch_summary_uses_readable_theme_text_instead_of_fixed_dark_foreground(self):
        from PyQt5 import QtGui
        import theme
        import test_dashboard_runtime as DASH
        saved = (self.app.styleSheet(), self.app.palette(), self.app.font(), theme.THEME_NAME)
        try:
            for name in ("github", "openzen"):
                with patch.object(DAILY.MD.GUI, "load_saved_choices", return_value={"theme": name}):
                    DAILY.MD.GUI.configure_application(self.app)
                self.window.show()
                self.window.main_tabs.setCurrentIndex(1)
                self.window.tabs.setCurrentWidget(self.window.multi_tab)
                self.window.lb_multi_sum.setText("完成 0 / 待检查 12 / 失败 0 / 取消 0 / 共 12")
                self.app.processEvents()
                self.window.lb_multi_sum.ensurePolished()
                palette = self.window.lb_multi_sum.palette()
                self.assertGreaterEqual(DASH.DashboardThemeTests.contrast(
                    palette.color(QtGui.QPalette.WindowText), palette.color(QtGui.QPalette.Window)), 4.5)
        finally:
            self.app.setStyleSheet(saved[0])
            self.app.setPalette(saved[1])
            self.app.setFont(saved[2])
            theme.set_theme(saved[3])

    def test_full_batch_summary_fits_without_hiding_total_at_both_window_sizes(self):
        from PyQt5 import QtCore
        import theme
        saved = (self.app.styleSheet(), self.app.palette(), self.app.font(), theme.THEME_NAME)
        try:
            with patch.object(DAILY.MD.GUI, "load_saved_choices", return_value={"theme": "github"}):
                DAILY.MD.GUI.configure_application(self.app)
            self.window.show()
            self.window.main_tabs.setCurrentIndex(1)
            self.window.tabs.setCurrentWidget(self.window.multi_tab)
            label = self.window.lb_multi_sum
            label.setText("完成 0 / 待检查 12 / 失败 0 / 取消 0 / 共 12")
            for width in (1280, 1580):
                self.window.resize(width, 980)
                self.app.processEvents()
                area = label.contentsRect()
                needed = label.fontMetrics().boundingRect(
                    QtCore.QRect(0, 0, area.width(), 1000), QtCore.Qt.TextWordWrap, label.text())
                self.assertLessEqual(needed.height(), area.height())
                self.assertLessEqual(needed.width(), area.width())
                self.assertLessEqual(label.fontMetrics().horizontalAdvance(label.text()), area.width())
        finally:
            self.app.setStyleSheet(saved[0])
            self.app.setPalette(saved[1])
            self.app.setFont(saved[2])
            theme.set_theme(saved[3])

    def test_real_two_account_main_router_keeps_manual_state_and_reason_after_thread_finishes(self):
        rows = DAILY.accounts()
        games = {rows[0]["account"]: MANUAL.manual_game(),
                 rows[1]["account"]: CAT.CategoryGame(ready=False)}
        for row in rows:
            game = games[row["account"]]
            game.bot.role = dict(row["primary_role"], lev=100)

        def login(account, *args, **kwargs):
            game = games[account]
            return SimpleNamespace(fetch_roles=lambda server: [game.bot.role],
                                   connect=lambda role: game.bot, _pending_cli=None, last_error="")

        before, params = self.window.checked_keys(), deepcopy(self.window.params)
        options = deepcopy(params)
        options["act_weekly"] = {"do": True, "dry_run": False}
        self.window.params = options
        self.window._check_only(["act_weekly"])
        results = []
        self.window.multi_batch_finished.connect(lambda value: results.append(value))
        with patch.object(AD, "load_accounts", return_value=rows), \
                patch.object(OL, "OfflineLogin", side_effect=login), \
                patch.object(TR.Runner, "ensure_alive", return_value=True), \
                patch.object(TF, "make_r", side_effect=lambda bot, *args: next(
                    game.reader for game in games.values() if game.bot is bot)), \
                patch.object(AC, "load", return_value=games[rows[0]["account"]].data), \
                patch.object(self.window, "_confirm_spend", return_value=True):
            self.window.btn_multi.click()
            self.assertFalse(self.window.btn_multi.isEnabled())
            self.spin(lambda: bool(results))
        first = results[0][rows[0]["account"]]
        self.assertEqual((first["ok"], first["fail"], first["manual"]), (0, 0, 1))
        self.assertEqual(first["taskResults"]["act_weekly"]["kind"], "manual")
        row = self.window.multi_rows[rows[0]["account"]]
        self.assertIn("待手动", self.window.tb_multi.item(row, 3).text())
        self.assertIn("每周活动", self.window.tb_multi.item(row, 5).toolTip())
        self.assertIn("需先选择并锁定伙伴", self.window.tb_multi.item(row, 5).toolTip())
        self.assertIn("待手动 1", self.window.tb_multi.item(row, 4).toolTip())
        self.assertIn("完成 1 / 待检查 1 / 失败 0", self.window.lb_multi_sum.text())
        self.assertTrue(self.window.btn_multi.isEnabled())
        self.assertFalse(self.window.multi_worker.isRunning())
        self.assertEqual(self.window.checked_keys(), ["act_weekly"])
        self.assertEqual(self.window.params, options)
        for game in games.values():
            self.assertFalse(any(command in (16604, 29202, 29203, 29204)
                                 for command, _ in game.client.sent))
        self.window.params = params
        self.window._check_only(before)


if __name__ == "__main__":
    unittest.main()
