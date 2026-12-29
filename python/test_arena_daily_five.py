"""Daily arena victories survive reruns and uncertain settlements."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import arena_runtime as arena
from test_arena_runtime import ArenaSession


class DailyFiveTests(unittest.TestCase):
    def setUp(self):
        self.temp = TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.path = Path(self.temp.name) / "wins.sqlite3"
        self.patch = patch.object(arena, "DAILY_WINS_DB", self.path)
        self.patch.start()
        self.addCleanup(self.patch.stop)

    def session(self, **kwargs):
        session = ArenaSession(**kwargs)
        session.bot.role = {"rid": 123, "srv_id": "fixture"}
        session.cli.now = lambda: 1794000000
        return session

    def run_daily(self, session):
        return arena.run_arena(session, target_wins=5, max_fights=10,
                               daily_five=True, daily_only=False)

    def test_partial_progress_and_same_day_repeat(self):
        first = self.session(daily_value=2, settlements=(1, 1, 1, 1, 1))
        result = self.run_daily(first)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["dailyWins"], 5)
        self.assertEqual(first.commands().count(20203), 5)
        again = self.session(daily_finish=2, daily_value=3)
        result = self.run_daily(again)
        self.assertTrue(result["ok"])
        self.assertEqual(result["dailyWins"], 5)
        self.assertNotIn(20203, again.commands())

    def test_losses_do_not_count_as_wins(self):
        session = self.session(daily_value=2, settlements=(2, 1, 1, 1, 1, 1))
        result = self.run_daily(session)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["completed"], 6)
        self.assertEqual(result["dailyWins"], 5)

    def test_unknown_settlement_blocks_next_run(self):
        first = self.session(daily_value=2, settlements=(None,))
        self.assertFalse(self.run_daily(first)["ok"])
        again = self.session(daily_value=2)
        result = self.run_daily(again)
        self.assertFalse(result["ok"])
        self.assertNotIn(20203, again.commands())
        self.assertIn("未确认", result["msg"])

    def test_completed_participation_does_not_count_as_confirmed_wins(self):
        session = self.session(daily_finish=2, daily_value=3, settlements=(1, 1, 1, 1, 1))
        result = self.run_daily(session)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["dailyWinsBefore"], 0)
        self.assertEqual(result["dailyWins"], 5)

    def test_verified_busy_rejection_picks_a_different_opponent(self):
        session = self.session(settlements=(1,))
        original_send = session.send
        challenges = []

        def send(command, values=None, **options):
            if command == 20203:
                challenges.append(values["rid"])
                if len(challenges) == 1:
                    return {"code": 0, "msg": "該玩家正忙著其他挑戰，請稍後再試"}
            return original_send(command, values, **options)

        session.send = send
        result = arena.run_arena(session, target_wins=1, max_fights=3,
                                 daily_five=True, retry_busy=True)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(challenges, [42, 43])
        self.assertEqual(result["dailyWins"], 1)


if __name__ == "__main__":
    unittest.main()
