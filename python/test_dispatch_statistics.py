"""Dispatch reward estimates are separate from confirmed diamond debits."""

from pathlib import Path
import tempfile
import unittest

import care_settings
from spending import BudgetGate
from test_dispatch_claim_rewards import ClaimGame
from test_guildbox_runtime import order, orders
from guildbox_runtime import run_dispatch_claim


class DispatchStatisticsTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.gate = BudgetGate("test", "h365", {"rid": 7, "srv_id": "fixture"},
                               lambda: 1793500000, path=Path(self.directory.name) / "ledger.db")

    def test_default_is_authorized_but_existing_explicit_choice_is_preserved(self):
        self.assertTrue(care_settings.defaults()["dispatch"]["diamond_refresh"])
        settings = care_settings.defaults()
        settings["dispatch"]["diamond_refresh"] = False
        self.assertFalse(care_settings.validate(settings)["dispatch"]["diamond_refresh"])

    def test_confirmed_claim_records_only_direct_diamond_config_and_is_idempotent(self):
        game = ClaimGame()
        game.cli._budget_gate = self.gate
        game.voyage = orders(order(1, order_bid=10205), order(2, order_bid=10401))
        result = run_dispatch_claim(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.gate.dispatch_summary()["reward"], 60)
        self.assertEqual(self.gate.dispatch_summary()["orders"], 2)
        prepared = self.gate.dispatch_prepare(
            [order(1, order_bid=10205), order(2, order_bid=10401)],
            {"10205": {"award": [[3, 60]]}, "10401": {"award": [[14001, 1]]}})
        self.gate.dispatch_confirm(prepared, [1, 2])
        self.assertEqual(self.gate.dispatch_summary()["reward"], 60)

    def test_unknown_claim_and_missing_config_are_not_reported_as_confirmed_income(self):
        game = ClaimGame()
        game.cli._budget_gate = self.gate
        game.voyage = orders(order(1, order_bid=10205))
        game.overrides[23806] = OSError("lost")
        self.assertFalse(run_dispatch_claim(game).ok)
        totals = self.gate.dispatch_summary()
        self.assertEqual((totals["reward"], totals["orders"], totals["uncertain"]), (0, 0, 1))
        prepared = self.gate.dispatch_prepare([order(2, order_bid=99999)], {})
        self.gate.dispatch_confirm(prepared, [2])
        self.assertEqual(self.gate.dispatch_summary()["uncertain"], 2)

    def test_separate_identity_and_confirmed_debit(self):
        debit = self.gate.begin("dispatch", 30, 5000)
        debit.sent()
        debit.confirm(30)
        other = BudgetGate("other", "h365", {"rid": 7, "srv_id": "fixture"},
                           lambda: 1793500000, path=self.gate.path)
        self.assertEqual(self.gate.dispatch_summary()["spent"], 30)
        self.assertEqual(other.dispatch_summary()["spent"], 0)

    def test_assigned_reward_is_expected_then_confirmed_once(self):
        row = order(1, order_bid=10205)
        rules = {"10205": {"award": [[3, 60]]}}
        self.gate.dispatch_assigned(row, rules)
        self.gate.dispatch_assigned(row, rules)
        totals = self.gate.dispatch_summary()
        self.assertEqual((totals["expected"], totals["reward"], totals["assigned"]), (60, 0, 1))
        prepared = self.gate.dispatch_prepare([row], rules)
        self.gate.dispatch_confirm(prepared, [1])
        totals = self.gate.dispatch_summary()
        self.assertEqual((totals["expected"], totals["reward"], totals["assigned"]), (60, 60, 0))

    def test_unlimited_bypasses_limits_but_keeps_reserve(self):
        policy = self.gate.settings()
        policy["day_limit"] = 0
        policy["categories"]["dispatch"] = 0
        self.gate.policy = policy
        with self.assertRaises(Exception):
            self.gate.begin("dispatch", 30, 5000)
        debit = self.gate.begin("dispatch", 30, 5000, unlimited=True)
        debit._finish("cancelled")
        with self.assertRaises(Exception):
            self.gate.begin("dispatch", 30, 1010, unlimited=True)


if __name__ == "__main__":
    unittest.main()
