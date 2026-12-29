"""Run staged original producers against closed receipts, with zero network."""
from copy import deepcopy
from datetime import datetime, timedelta, timezone
import importlib.util
import json
from pathlib import Path
import tempfile
import time
import unittest
from unittest.mock import patch

import paths
import spend_disposition as D
import spending
from test_quick_battle_paid import PaidGame

STAGE = Path(__file__).resolve().parents[1] / "reports/tauri-function-migration-20261113/functional-fast-20261115/terminal-spend-staging/bot"


def staged(name):
    spec = importlib.util.spec_from_file_location("staged_disposition_" + name, STAGE / (name + ".py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class ProducerDispositionTests(unittest.TestCase):
    def test_quick_current_read_new_id_sends_once_and_retains_old_tombstone(self):
        runtime = staged("daily_rewards_runtime")
        for age in (0, 1):
            with self.subTest(age=age), tempfile.TemporaryDirectory() as temporary, patch.object(paths, "APP_DIR", temporary):
                game = PaidGame(0)
                game.gold = 2000
                game.cli._requires_budget = True
                game.cli._budget_gate = spending.BudgetGate("fixture", "fixture", game.bot.role,
                    lambda: int(time.time()), str(Path(temporary) / "budget.sqlite3"))
                role = [game.bot.role["rid"], game.bot.role["srv_id"]]
                today = datetime.now(timezone(timedelta(hours=8))).date()
                old = {"schema": 1, "identity": role, "pending": {"day": str(today - timedelta(days=age)),
                       "before": deepcopy(game.state), "items": 0, "gold": 2000, "cost": 50}, "confirmed": []}
                closed = D.terminate(json.dumps(old).encode(), "quickbattle")
                folder = Path(temporary) / "quick_battle_receipts"
                folder.mkdir()
                path = folder / (D.digest(json.dumps(role).encode()) + ".json")
                path.write_text(json.dumps(closed), encoding="utf-8")
                attempted = []
                def on_send(command):
                    if command == 13004:
                        attempted.append(json.loads(path.read_text(encoding="utf-8"))["pending"])
                game.on_send = on_send
                result = runtime.run_quick_battle(game, {"times": 1})
                after = json.loads(path.read_text(encoding="utf-8"))
                self.assertEqual(after["administrativeTerminations"], closed["administrativeTerminations"])
                if age:
                    self.assertTrue(result.ok, result.detail)
                    self.assertEqual(len(attempted), 1)
                    self.assertRegex(attempted[0]["attemptId"], r"^[0-9a-f]{32}$")
                    self.assertEqual(attempted[0]["day"], str(today))
                    self.assertTrue(any(code == 13006 for code, _ in game.calls))
                else:
                    self.assertFalse(result.ok)
                    self.assertEqual(attempted, [])
                    self.assertEqual(after, closed)

    def test_stone_writer_never_replays_closed_day_and_assigns_new_attempt_id(self):
        runtime = staged("stonedun_runtime")
        with tempfile.TemporaryDirectory() as temporary, patch.object(runtime, "PAID_RECEIPTS", Path(temporary)):
            role = {"rid": 7, "srv_id": "ns_300"}
            old = {"schema": 1, "role": [7, "ns_300"], "pending": {"day": 20759, "before": {}, "cost": 100}, "confirmed": []}
            closed = D.terminate(json.dumps(old).encode(), "stonedun")
            path = Path(temporary) / (D.digest(json.dumps(old["role"]).encode()) + ".json")
            path.write_text(json.dumps(closed), encoding="utf-8")
            with runtime.paid_receipt(role) as write:
                with self.assertRaises(ValueError):
                    write({"day": 20759, "cost": 100})
                write({"day": 20760, "cost": 100, "before": {"fresh": True}})
            value = json.loads(path.read_text(encoding="utf-8"))
            self.assertRegex(value["pending"]["attemptId"], r"^[0-9a-f]{32}$")
            self.assertEqual(value["administrativeTerminations"], closed["administrativeTerminations"])

    def test_supplement_original_identity_remains_permanent_tombstone(self):
        runtime = staged("exploration_shop")
        with tempfile.TemporaryDirectory() as temporary, patch.object(paths, "APP_DIR", temporary):
            role = {"rid": 7, "srv_id": "ns_300"}
            identity = [7, "ns_300", "activity-supplement", 20758]
            old = {"schema": 1, "identity": identity, "state": "pending", "history": [], "before": {}, "selected": ["fastcombat"]}
            closed = D.terminate(json.dumps(old).encode(), "activity-supplement")
            path = runtime.receipt_path(identity)
            path.parent.mkdir()
            path.write_text(json.dumps(closed), encoding="utf-8")
            for allow_confirmed in (True, False):
                with self.assertRaisesRegex(ValueError, "行政终止"):
                    with runtime.SpendReceipt(role, "activity-supplement", 20758, allow_confirmed=allow_confirmed):
                        self.fail("old operation was replayed")
            self.assertEqual(json.loads(path.read_text(encoding="utf-8")), closed)


if __name__ == "__main__":
    unittest.main()
