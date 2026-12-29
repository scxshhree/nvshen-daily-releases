"""Unfinished daily goals are not transport success or workflow failure."""

from copy import deepcopy
import unittest
from unittest.mock import patch

import daily_runtime as DR
import task_feature as TF
import task_runner as TR
from task_registry import Task, TaskResult
import test_daily_reward_tail as TAIL


class PendingSession(TAIL.TailSession):
    def __init__(self):
        super().__init__()
        for row in self.daily:
            row["finish"] = 2
            if row["id"] in (90007, 90013):
                row.update(finish=0, progress=[{
                    "id": 1, "value": 1 if row["id"] == 90007 else 2,
                    "target": 0, "target_val": 5 if row["id"] == 90007 else 3}])

    def route(self, command, values):
        if command == 20301:
            self.after_send(command)
            return {"code": 0, "msg": "Fixture insufficient activity",
                    "activity": values["activity"]}
        return super().route(command, values)


class DailyPendingTests(unittest.TestCase):
    def setUp(self):
        self.game = PendingSession()
        original = TF._ask

        def immediate(*args, **kwargs):
            kwargs["quiet"] = 0
            return original(*args, **kwargs)

        for replacement in (
                patch.object(TF, "make_r", return_value=self.game.reader),
                patch.object(TF, "_ask", side_effect=immediate),
                patch.object(TR.Runner, "ensure_alive", return_value=True)):
            replacement.start()
            self.addCleanup(replacement.stop)

    def run_flow(self, **options):
        return DR.run_daily_flow(self.game.bot, keys=options.pop("keys", []), **options)

    def test_verified_unfinished_guildboss_and_quick_combat_are_pending(self):
        before = deepcopy(self.game.daily)
        result = self.run_flow()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(DR.daily_outcome(result), "pending")
        final = result.replies[-1]["finalization"]
        self.assertEqual({row["id"] for row in final["pending"]}, {90007, 90013})
        self.assertEqual(final["chests"], list(DR.TIERS))
        self.assertEqual(self.game.daily, before)
        self.assertEqual(result.done, 0)
        self.assertIn("未达标", result.detail)
        self.assertFalse({10406, 20301, 13004, 21303, 21308}
                         & {cmd for cmd, _ in self.game.client.sent})

    def test_pending_dispatch_and_missing_unearned_chest_are_not_errors(self):
        for row in self.game.daily:
            if row["id"] == 90020:
                row.update(finish=0, progress=[{
                    "id": 1, "value": 2, "target": 0, "target_val": 3}])
        self.game.boxes = [25, 50, 75]
        result = self.run_flow()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(DR.daily_outcome(result), "pending")
        final = result.replies[-1]["finalization"]
        self.assertEqual(final["chests"], [25, 50, 75])
        self.assertEqual(final["errors"], [])
        self.assertEqual(final["refused"][0]["tier"], 100)
        self.assertEqual(sum(cmd == 20301 for cmd, _ in self.game.client.sent), 1)

    def test_pending_does_not_hide_failed_child_or_its_verified_count(self):
        catalog = {"fixture": Task("fixture", "Fixture", "test",
                                  lambda *_: TaskResult(False, 2, "Fixture unknown ACK"))}
        with patch.object(TR, "build_tasks", return_value=catalog):
            result = self.run_flow(keys=["fixture"])
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 2)
        self.assertEqual(DR.daily_outcome(result), "error")
        self.assertIn("Fixture", result.detail)

    def test_unknown_task_is_still_error_with_unfinished_objectives(self):
        result = self.run_flow(keys=["fixture-missing"])
        self.assertFalse(result.ok)
        self.assertEqual(DR.daily_outcome(result), "error")

    def test_missing_daily_row_is_error_not_pending(self):
        self.game.daily = [row for row in self.game.daily if row["id"] != 90000]
        result = self.run_flow()
        self.assertFalse(result.ok)
        self.assertEqual(DR.daily_outcome(result), "error")
        self.assertIn("未返回", result.detail)

    def test_unconfirmed_chest_ack_is_error_and_never_replayed(self):
        self.game.boxes = [25, 50, 75]
        original = self.game.client.handler
        self.game.client.handler = lambda command, values: (
            None if command == 20301 else original(command, values))
        result = self.run_flow()
        self.assertFalse(result.ok)
        self.assertEqual(DR.daily_outcome(result), "error")
        self.assertEqual(sum(cmd == 20301 for cmd, _ in self.game.client.sent), 1)

    def test_stop_still_prevents_finalization(self):
        stopped = [False]

        def cancel(*_):
            stopped[0] = True
            return TaskResult(True, 0, "Fixture cancelled", idle=True)

        catalog = {"fixture": Task("fixture", "Fixture", "test", cancel)}
        with patch.object(DR, "finish_daily") as finish, \
                patch.object(TR, "build_tasks", return_value=catalog):
            result = self.run_flow(keys=["fixture"], stop=lambda: stopped[0])
        self.assertFalse(result.ok)
        finish.assert_not_called()
        self.assertEqual(DR.daily_outcome(result, stopped=True), "stopped")

    def test_completed_list_still_requires_all_chests(self):
        for row in self.game.daily:
            row.update(finish=2, progress=[])
        self.game.boxes = [25, 50, 75]
        result = self.run_flow()
        self.assertTrue(result.ok)
        self.assertEqual(DR.daily_outcome(result), "pending")

    def test_fully_verified_goals_remain_complete(self):
        for row in self.game.daily:
            row.update(finish=2, progress=[])
        result = self.run_flow()
        self.assertTrue(result.ok)
        self.assertEqual(DR.daily_outcome(result), "complete")


if __name__ == "__main__":
    unittest.main()
