"""Arena consumes the same complete request-scoped bag as other task readers."""

from copy import deepcopy
import json
from pathlib import Path
import unittest
from unittest.mock import patch

import arena_runtime as A
import fast_runner as FR
import nvshen_bot as NB
import task_feature as TF
import task_runner as TR
import test_arena_runtime as BASE
from test_bag_snapshot_runtime import page


class ArenaBagTests(unittest.TestCase):
    def session(self, *, raw=False, tickets=3, frames=None, returned=None, change=None):
        session = BASE.ArenaSession(free=0, tickets=tickets, settlements=(1, 1, 1))
        session.cli.codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        original = session.send

        def send(command, values=None, **options):
            if command != 10500:
                return original(command, values, **options)
            session.calls.append((command, values or {}))
            from query_runtime import merge_bag_reply
            native = [(10500, page(1, 99, 1)),
                      (10504, {"item_list": page(2, 10103, session.tickets)["item_list"]})]
            current = deepcopy(native if frames is None else frames)
            typed = []
            for code, value in current:
                body = session.cli.codec.enc_fields(session.cli.codec.recv[str(code)], value) if raw else value
                session.cli.frames.append((code, body))
                typed.append((code, session.cli.codec.decode(code, body) if raw else value))
            if change:
                change(session)
            return deepcopy(returned) if returned is not None else merge_bag_reply(10500, typed)

        session.send = send
        return session

    def run_arena(self, session, **options):
        return A.run_arena(session, max_buy=0, target_fights=1, max_fights=1, **options)

    def test_supplement_only_tickets_are_usable_without_purchase(self):
        session = self.session()
        result = self.run_arena(session)
        self.assertTrue(result["ok"], result)
        self.assertEqual(result["completed"], 1)
        self.assertEqual(session.commands().count(20203), 1)
        self.assertNotIn(20207, session.commands())

    def test_raw_native_codec_frames_use_the_same_full_bag(self):
        session = self.session(raw=True)
        result = self.run_arena(session)
        self.assertTrue(result["ok"], result)
        self.assertEqual(result["completed"], 1)

    def test_registered_and_fast_entries_both_use_supplement_tickets(self):
        for adapter in ("registered", "fast"):
            with self.subTest(adapter=adapter):
                session = self.session()
                with patch.object(TF, "make_r", return_value=session):
                    options = {"arena": {"times": 1, "max_fights": 1, "max_buy": 0}}
                    result = (TR._mk_arena2().run(session.bot, {"params": options, "log": lambda _: None})
                              if adapter == "registered" else FR._run_fx_result("fx_fest", session.bot, options))
                self.assertTrue(result.ok, result.detail)
                self.assertEqual(result.done, 1)
                self.assertNotIn(20207, session.commands())

    def test_historical_or_other_bag_supplements_cannot_supply_tickets(self):
        for kind in ("historical", "other-bag"):
            session = self.session(tickets=0, frames=[
                (10500, page(1, 99, 1)),
                (10505, {"item_list": page(2, 10103, 10)["item_list"]})])
            if kind == "historical":
                session.cli.frames.append((10504, {"item_list": page(3, 10103, 10)["item_list"]}))
            result = self.run_arena(session)
            self.assertTrue(result["ok"], result)
            self.assertTrue(result["idle"])
            self.assertNotIn(20203, session.commands())

    def test_identical_supplement_instance_is_not_double_counted(self):
        session = self.session(tickets=1, frames=[
            (10500, page(1, 99, 1)),
            (10504, {"item_list": page(2, 10103, 1)["item_list"]}),
            (10504, {"item_list": page(2, 10103, 1)["item_list"]})])
        result = self.run_arena(session)
        self.assertTrue(result["ok"], result)
        self.assertEqual(result["completed"], 1)
        self.assertEqual(session.tickets, 0)

    def test_conflicting_supplement_is_not_partial_success_or_purchase(self):
        session = self.session(frames=[
            (10500, page(1, 10103, 1)),
            (10504, {"item_list": page(1, 10103, 2)["item_list"]})])
        result = self.run_arena(session)
        self.assertFalse(result["ok"])
        self.assertNotIn(20203, session.commands())
        self.assertNotIn(20207, session.commands())

    def test_mismatched_returned_and_native_bag_never_authorizes_a_fight(self):
        session = self.session(returned=page(1, 10103, 50))
        result = self.run_arena(session)
        self.assertFalse(result["ok"])
        self.assertNotIn(20203, session.commands())

    def test_new_socket_during_ticket_read_never_authorizes_a_fight(self):
        session = self.session(change=lambda game: setattr(game.cli, "sock", object()))
        result = self.run_arena(session)
        self.assertFalse(result["ok"])
        self.assertNotIn(20203, session.commands())

    def test_three_retained_main_bags_reproduce_the_missing_ticket_bug(self):
        folder = Path(__file__).resolve().parents[1] / "reports/python-daily-free-deficits-20261030-0152"
        by_role = {value["role"]: value for path in folder.glob("slot*.json")
                   for value in [json.loads(path.read_text(encoding="utf-8"))]}
        for role in ("demo_user", "demo_user", "demo_user"):
            with self.subTest(role=role):
                bag = next(row["reply"] for row in by_role[role]["inspections"] if row["cmd"] == 10500)
                tickets = sum(row["quantity"] for row in bag["item_list"] if row["base_id"] == 10103)
                self.assertGreater(tickets, 3)
                base = dict(bag, item_list=[row for row in bag["item_list"] if row["base_id"] != 10103])
                extra = {"item_list": [row for row in bag["item_list"] if row["base_id"] == 10103]}
                session = self.session(tickets=tickets, frames=[(10500, base), (10504, extra)])
                result = self.run_arena(session)
                self.assertTrue(result["ok"], result)
                self.assertEqual(result["completed"], 1)
                self.assertNotIn(20207, session.commands())


if __name__ == "__main__":
    unittest.main()
