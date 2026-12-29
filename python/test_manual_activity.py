"""Manual partner setup is pending work, never a completed or failed query."""

from copy import deepcopy
import unittest
from unittest.mock import patch

import activity_cadence as AC
import activity_rewards as AR
import task_feature as TF
import task_runner as TR
from task_registry import TaskResult, task_result_kind, task_result_summary
import test_activity_categories as CAT
from test_activity_rewards import FakeBot, classic, context
import test_task_result_summary as SUMMARY


def manual_game():
    game = CAT.CategoryGame()
    original = game.route
    game.events[0].update(panel_type=155)

    def route(command, values):
        if command == 29200:
            return classic(bid=0, locked=0, expiry=game.clock + 5000)
        return original(command, values)

    game.route = route
    game.client.handler = route
    return game


class ManualActivityTests(unittest.TestCase):
    run_category = CAT.CategoryTests.run_category
    writes = CAT.CategoryTests.writes

    def test_confirmed_unselected_and_unlocked_partner_are_explicit_manual_only_in_execute(self):
        for bid, locked in ((0, 0), (100, 0)):
            for dry in (False, True):
                bot = FakeBot({29200: [classic(bid=bid, locked=locked)]})
                result = AR.run_starup(bot, context(dry_run=dry), setup=False)
                self.assertTrue(result.ok)
                self.assertEqual(result.manual, not dry)
                self.assertTrue(result.skipped)
                self.assertEqual(result.done, 0)
                self.assertEqual([command for command, _ in bot.calls], [29200])

    def test_bad_missing_and_expired_partner_states_never_become_manual(self):
        for value in (None, dict(classic(), choose_partner_bid=True),
                      dict(classic(), islock=2), classic(bid=0, locked=0, expiry=90)):
            result = AR.run_starup(FakeBot({29200: [value]}), context(), setup=False)
            self.assertFalse(result.manual)
            if value and value.get("end_time") == 90:
                self.assertTrue(result.idle)
            else:
                self.assertFalse(result.ok)

    def test_real_category_router_keeps_manual_incomplete_without_any_setup_or_claim(self):
        game = manual_game()
        result = self.run_category(game)
        self.assertFalse(result.ok)
        self.assertTrue(result.manual)
        self.assertFalse(result.idle)
        self.assertFalse(result.skipped)
        self.assertEqual(result.status_text, "待手动")
        self.assertTrue(result.replies[0]["manualPending"])
        self.assertTrue(next(row for row in result.replies[1:] if row.get("key") == "starup")["manualPending"])
        self.assertIn("需先选择并锁定伙伴", result.detail)
        self.assertEqual(self.writes(game), [])
        self.assertFalse(any(command in (29201, 29202, 29203, 29204) for command, _ in game.client.sent))

    def test_partial_reward_count_survives_manual_pending_but_task_is_not_success(self):
        game = manual_game()
        game.events.append(dict(game.events[0], bid=6, panel_type=16))
        game.ends[6] = game.clock + 5000
        game.data["per_bid"]["6"] = {"period_days": 7}
        result = self.run_category(game)
        self.assertFalse(result.ok)
        self.assertTrue(result.manual)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.writes(game), [(16604, {"bid": 6, "aim": 7, "arg": 0})])
        self.assertEqual(result.status_text, "待手动（已完成 1）")
        self.assertEqual(task_result_kind("act_weekly", result), "manual")

    def test_real_query_error_overrides_manual_pending_and_preserves_confirmed_actions(self):
        for value in (None, {"bid": 6}, {"bid": 6, "_dec_err": "fixture"}):
            game = manual_game()
            game.events.append(dict(game.events[0], bid=6, panel_type=16))
            game.ends[6] = game.clock + 5000
            game.data["per_bid"]["6"] = {"period_days": 7}
            game.override = lambda command, reply: value if command == 16603 else reply
            result = self.run_category(game)
            self.assertFalse(result.ok)
            self.assertFalse(result.manual)
            self.assertEqual(result.status_text, "失败")
            self.assertEqual(task_result_kind("act_weekly", result), "failed")
            self.assertEqual(self.writes(game), [])

    def test_preview_does_not_turn_manual_selection_into_execution_or_failure(self):
        game = manual_game()
        result = self.run_category(game, options={"do": True, "dry_run": True})
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertFalse(result.manual)
        self.assertEqual(task_result_kind("act_weekly", result), "skipped")
        self.assertEqual(self.writes(game), [])

    def test_unknown_claim_after_manual_setup_refusal_remains_failure_and_is_not_replayed(self):
        game = manual_game()
        game.events.append(dict(game.events[0], bid=6, panel_type=16))
        game.ends[6] = game.clock + 5000
        game.data["per_bid"]["6"] = {"period_days": 7}
        game.ack = None
        result = self.run_category(game)
        self.assertFalse(result.ok)
        self.assertFalse(result.manual)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.writes(game)), 1)
        self.assertIn("结果未知", result.detail)
        self.assertEqual(result.status_text, "失败")

    def test_late_stop_or_socket_change_cannot_preserve_manual_instead_of_failure(self):
        for change in ("stop", "socket"):
            game = manual_game()
            stopped = [False]
            original = game.route

            def route(command, values):
                result = original(command, values)
                if command == 29200:
                    if change == "stop":
                        stopped[0] = True
                    else:
                        game.client.sock = object()
                return result

            game.route = route
            game.client.handler = route
            result = self.run_category(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok)
            self.assertFalse(result.manual)
            self.assertEqual(task_result_kind("act_weekly", result), "failed")
            self.assertEqual(self.writes(game), [])

    def test_manual_count_never_counts_as_completed_or_ready_and_leaves_old_summary_unchanged(self):
        results = {"act_weekly": TaskResult(False, 1, "Fixture", manual=True),
                   "act_perm": TaskResult(False, 0, "Bad query"),
                   "mail": TaskResult(True, 2)}
        self.assertEqual(task_result_summary(results),
                         "完成 1 / 就绪 0\n跳过 0 / 失败 1\n未执行 0 / 查询 0\n待手动 1")
        self.assertEqual(task_result_summary({}),
                         "完成 0 / 就绪 0\n跳过 0 / 失败 0\n未执行 0 / 查询 0")


class ManualMainTests(unittest.TestCase):
    setUpClass = classmethod(SUMMARY.MainResultSummaryTests.setUpClass.__func__)
    setUp = SUMMARY.MainResultSummaryTests.setUp
    cleanup_window = SUMMARY.MainResultSummaryTests.cleanup_window
    spin = SUMMARY.MainResultSummaryTests.spin
    event = SUMMARY.MainResultSummaryTests.event
    connect_fixture = SUMMARY.MainResultSummaryTests.connect_fixture

    def test_actual_main_worker_uses_real_router_and_displays_manual_without_crediting_completion(self):
        game = manual_game()
        game.bot = self.bot
        game.reader.bot = self.bot
        self.bot.cli = game.client
        self.connect_fixture()
        selection, settings = self.window.checked_keys(), deepcopy(self.window.params)
        options = deepcopy(settings)
        options["act_weekly"] = {"do": True, "dry_run": False}
        results = []
        self.window.task_batch_finished.connect(lambda mode, value: results.append(value))
        with patch.object(TF, "make_r", return_value=game.reader), \
                patch.object(AC, "load", return_value=game.data):
            self.assertTrue(self.window._start_worker(["act_weekly"], action="run", params=options))
            self.spin(lambda: bool(results))
        result = results[0]["act_weekly"]
        self.assertFalse(result.ok)
        self.assertTrue(result.manual)
        self.assertEqual(self.window.tb_stats.item(0, 1).text(), "待手动")
        self.assertIn("需先选择并锁定伙伴", self.window.tb_stats.item(0, 1).toolTip())
        self.assertEqual(self.window.lb_info.text(),
                         "完成 0 / 就绪 0\n跳过 0 / 失败 0\n未执行 0 / 查询 0\n待手动 1")
        self.assertTrue(self.window.btn_start.isEnabled())
        self.assertFalse(self.window.worker.isRunning())
        self.assertEqual(self.window.checked_keys(), selection)
        self.assertEqual(self.window.params, settings)
        self.assertFalse(any(command in (16604, 29202, 29203, 29204)
                             for command, _ in game.client.sent))
        self.bot.close.assert_not_called()


if __name__ == "__main__":
    unittest.main()
