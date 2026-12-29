import json
from contextlib import closing
from pathlib import Path
import sqlite3
import tempfile
import unittest
from unittest.mock import patch

import spend_disposition as subject


class DispositionTests(unittest.TestCase):
    def receipt(self, module="quickbattle", rid=7):
        value = {"schema": 1, "pending": {"day": "2026-11-01" if module == "quickbattle" else 20759,
                 "before": {"count": 3}, "cost": 50 if module == "quickbattle" else 100},
                 "confirmed": [{"proof": "already confirmed prefix"}], "foreign": {"keep": [1, 2]}}
        value["role" if module == "stonedun" else "identity"] = [rid, "ns_414" if rid == 60170 else "ns_300"]
        return value

    def raw(self, value):
        return json.dumps(value, ensure_ascii=True, indent=2).encode("utf-8")

    def test_paid_closure_preserves_exact_bytes_unknown_fields_prefix_and_not_settlement(self):
        for module in ("quickbattle", "stonedun"):
            old = self.receipt(module)
            raw = self.raw(old)
            new = subject.terminate(raw, module, resolved_at=1794931200)
            self.assertIsNone(new["pending"])
            self.assertEqual(new["confirmed"], old["confirmed"])
            self.assertEqual(new["foreign"], old["foreign"])
            terminal = new["administrativeTerminations"][0]
            self.assertEqual(subject.b64decode(terminal["originalBytesBase64"]), raw)
            self.assertEqual(terminal["originalReceipt"], old)
            self.assertEqual(terminal["originalPending"], old["pending"])
            self.assertFalse(terminal["settlementEstablished"])
            self.assertFalse(terminal["historicalReplayAllowed"])

    def test_old_and_earlier_days_never_rearm_fresh_later_day_requires_new_read(self):
        for module in ("quickbattle", "stonedun"):
            old = self.receipt(module)
            new = subject.terminate(self.raw(old), module, resolved_at=1794931200)
            day = subject._day(module, old)
            for proposed in (day - 1, day):
                with self.assertRaises(ValueError):
                    subject.require_new_day(new, module, [7, "ns_300"], proposed)
            subject.require_new_day(new, module, [7, "ns_300"], day + 1)
            with self.assertRaises(ValueError):
                subject.terminate(self.raw(new), module)

    def test_forged_confirmed_replay_binding_digest_and_prefix_are_rejected(self):
        base = subject.terminate(self.raw(self.receipt()), "quickbattle", resolved_at=1794931200)
        for key, forged in (("settlementEstablished", True), ("historicalReplayAllowed", True),
                            ("replayAllowed", True), ("disposition", "confirmed"),
                            ("role", [8, "ns_300"]), ("originalSha256", "0" * 64),
                            ("operationKey", "0" * 64), ("originalPending", {"day": "2026-11-02"})):
            new = json.loads(json.dumps(base))
            new["administrativeTerminations"][0][key] = forged
            with self.assertRaises((ValueError, KeyError)):
                subject.abandoned_days(new, "quickbattle", [7, "ns_300"])

    def test_historical_supplement_is_terminal_and_retains_same_immutable_operation_identity(self):
        old = {"schema": 1, "identity": [7, "ns_300", "activity-supplement", 20758],
               "state": "pending", "history": [], "before": {"activity": 95}, "selected": ["fastcombat"]}
        new = subject.terminate(self.raw(old), "activity-supplement", resolved_at=1794931200)
        self.assertEqual(new["state"], subject.TERMINAL)
        self.assertEqual(new["identity"], old["identity"])
        self.assertEqual(new["before"], old["before"])
        self.assertEqual(subject.abandoned_days(new, "activity-supplement", [7, "ns_300"]), [20758])
        with self.assertRaises(ValueError):
            subject.terminate(self.raw(new), "activity-supplement")

    def test_watcher_never_gets_a_mutation(self):
        with self.assertRaisesRegex(ValueError, "进程拥有"):
            subject.terminate(self.raw(self.receipt(rid=60170)), "quickbattle")

    def test_apply_keeps_accounted_sql_exact_and_rejects_stale_plans(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            directory = root / "quick_battle_receipts"
            directory.mkdir()
            path = directory / ("a" * 64 + ".json")
            path.write_bytes(self.raw(self.receipt()))
            with closing(sqlite3.connect(root / "diamond_spending.sqlite3")) as db:
                db.execute("CREATE TABLE entries (id TEXT,state TEXT,reserved INTEGER,spent INTEGER)")
                db.execute("INSERT INTO entries VALUES ('old','accounted',50,50)")
                db.commit()
            inventory = {"records": [{"file": "bot/quick_battle_receipts/" + path.name,
                                      "rid": 7, "server": "ns_300"}]}
            planned = subject.plan(root, inventory)
            before = subject.ledger_snapshot(root)
            # Exercise the durable writer without taking Windows-only locks in other CI hosts.
            from contextlib import nullcontext
            with patch.object(subject, "operation_lock", return_value=nullcontext()):
                self.assertEqual(subject.apply_plan(planned), [str(path)])
            self.assertEqual(subject.ledger_snapshot(root), before)
            self.assertEqual(before, [["old", "accounted", 50, 50]])
            with self.assertRaisesRegex(ValueError, "计划后变化"):
                subject.apply_plan(planned)


if __name__ == "__main__":
    unittest.main()
