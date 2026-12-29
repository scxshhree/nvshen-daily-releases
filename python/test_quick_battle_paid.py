"""Local tests for the first paid quick-battle tier and durable spending."""

from copy import deepcopy
import tempfile
import time
import unittest
from unittest.mock import patch

import daily_rewards_runtime as runtime
import paths
import spending
from test_quick_battle_runtime import QuickGame


class PaidGame(QuickGame):
    def assets(self, **kwargs):
        value = super().assets(**kwargs)
        return dict(value, red_gold=0)

    def send(self, command, values=None, **kwargs):
        if command == 13004:
            spending.check_wire(self.cli, command, b"")
            if not self.state["fast_combat_free_num"] and not self.items:
                self.calls.append((command, {}))
                self.on_send(command)
                if self.update:
                    self.state["fast_combat_num"] += 1
                    self.gold -= 50
                self.post()
                return deepcopy(self.ack)
        return super().send(command, values, **kwargs)


class PaidQuickBattleTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.patch = patch.object(paths, "APP_DIR", self.tmp.name)
        self.patch.start()
        self.addCleanup(self.patch.stop)
        self.game = PaidGame(2)
        self.game.gold = 2000
        self.game.cli._requires_budget = True
        self.game.cli._budget_gate = spending.BudgetGate(
            "fixture", "fixture", self.game.bot.role, lambda: int(time.time()),
            self.tmp.name + "/budget.sqlite3")

    def run_game(self, options=None):
        return runtime.run_quick_battle(self.game, options, log=lambda _: None)

    def test_default_follows_free_and_buys_once_even_at_limit(self):
        result = self.run_game({"times": 2})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual((result.done, result.replies[0]["paid"], self.game.gold), (3, 1, 1950))
        self.assertTrue(self.run_game({"times": 2}).idle)
        self.assertEqual(self.game.cli._budget_gate.summary()["spent"], 50)

    def test_100_and_200_tiers_and_disabled_are_never_bought(self):
        for used in (1, 2, 3):
            self.game.state.update(fast_combat_free_num=0, fast_combat_num=used)
            self.assertTrue(self.run_game().idle)
        self.game.state["fast_combat_num"] = 0
        self.assertTrue(self.run_game({"buy_50": False}).idle)
        self.assertFalse(any(command == 13004 for command, _ in self.game.calls))

    def test_unknown_ack_blocks_retry_and_is_accounted(self):
        self.game.state["fast_combat_free_num"] = 0
        self.game.ack = None
        self.assertFalse(self.run_game().ok)
        self.assertEqual(self.game.cli._budget_gate.summary()["accounted"], 50)
        self.game.state["fast_combat_num"] = 0
        self.assertFalse(self.run_game().ok)
        self.assertEqual(sum(command == 13004 for command, _ in self.game.calls), 1)

    def test_conservative_accounting_does_not_allow_quickbattle_retry(self):
        self.game.state["fast_combat_free_num"] = 0
        self.game.ack = None
        self.assertFalse(self.run_game().ok)
        gate = self.game.cli._budget_gate
        self.game.state["fast_combat_num"] = 0
        self.assertFalse(self.run_game().ok)
        self.assertEqual(sum(command == 13004 for command, _ in self.game.calls), 1)
        self.assertEqual(gate.summary()["accounted"], 50)

    def test_preflight_and_wire_without_permit_block_purchase(self):
        with self.assertRaises(spending.BudgetError):
            spending.check_wire(self.game.cli, 13004, b"")
        self.game.state["fast_combat_free_num"] = 0
        self.game.gold = 40
        self.assertFalse(self.run_game().ok)
        self.assertFalse(any(command == 13004 for command, _ in self.game.calls))

    def test_free_item_and_preview_never_require_budget(self):
        self.game.items = 1
        result = self.run_game({"times": 3, "buy_50": False})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual(self.game.cli._budget_gate.summary()["spent"], 0)
        preview = self.run_game({"dry_run": True})
        self.assertTrue(preview.skipped)


if __name__ == "__main__":
    unittest.main()
