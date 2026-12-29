"""Client quick-sacrifice rules and independent confirmation, without game access."""

import copy
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import dispatch_runtime as DR
import draw_guard as DG


def hero(pid, **changes):
    bid = next(int(bid) for bid, camp in DR.load_rules()["partners"].items() if camp == 1)
    return dict({"partner_id": pid, "bid": bid, "star": 2, "is_lock": [],
                 "resonate_lev": 0, "sp_bind": 0, "eqms": [], "artifacts": []}, **changes)


class Session:
    def __init__(self):
        self.cli = SimpleNamespace()
        self.heroes = [hero(i) for i in range(1, 31)] + [hero(31, star=13)]
        self.cap = len(self.heroes)
        self.calls = []
        self.preview = {"code": 1, "msg": "", "list": [{"id": 1, "num": 100}]}
        self.ack = None
        self.remove = True
        self.change_preview = False

    def send(self, cmd, values=None, **options):
        self.calls.append((cmd, copy.deepcopy(values or {})))
        if cmd == 11000:
            return copy.deepcopy({"num": self.cap, "buy_num": 0, "partners": self.heroes})
        if cmd == 11075:
            if self.change_preview:
                self.heroes[0]["star"] = 5
            return copy.deepcopy(self.preview)
        if cmd == 11076:
            if self.remove:
                selected = {row["partner_id"] for row in values["list"]}
                self.heroes = [row for row in self.heroes if row["partner_id"] not in selected]
            return copy.deepcopy(self.ack if self.ack is not None else {
                "code": 1, "msg": "", "list": values["list"]})
        raise AssertionError(cmd)


class DrawGuardTests(unittest.TestCase):
    def setUp(self):
        self.sleep = patch.object(DG.time, "sleep", return_value=None)
        self.sleep.start()
        self.addCleanup(self.sleep.stop)

    def test_quick_selection_is_one_to_three_stars_and_keeps_ten_per_camp(self):
        rows = [hero(i) for i in range(1, 31)] + [hero(31, star=4), hero(32, star=13)]
        selected, _ = DG.pick_low_star(rows)
        self.assertEqual(len(selected), 15)
        selected, _ = DG.pick_low_star(rows[:12], limit=15)
        self.assertEqual(len(selected), 2)
        self.assertEqual(DG.pick_low_star(rows[:10])[0], [])

    def test_lock_array_equipped_bound_resonant_and_unknown_are_protected(self):
        for change in ({"is_lock": [{"lock_type": 1, "is_lock": 1}]}, {"is_lock": None},
                       {"is_lock": 1}, {"is_lock": [{"lock_type": 2, "is_lock": True}]},
                       {"is_in_form": 1}, {"resonate_lev": 10}, {"sp_bind": 1},
                       {"eqms": [{"id": 1}]}, {"artifacts": [{"id": 1}]},
                       {"open_love": 1}, {"star": 0}, {"star": 4}, {"star": True}):
            with self.subTest(change=change):
                self.assertTrue(DG._is_protected(hero(1, **change))[0])
        self.assertFalse(DG._is_protected(hero(1, is_lock=[{"lock_type": 1, "is_lock": 0}]))[0])

    def test_malformed_roster_fails_without_sacrifice(self):
        for reply in ({}, {"num": 10, "buy_num": 0, "partners": [hero(1), hero(1)]},
                      {"num": True, "buy_num": 0, "partners": []}):
            session = Session()
            with patch.object(session, "send", return_value=reply), self.assertRaises(ValueError):
                DG.ensure_slots(session, need=3)

    def test_enough_slots_requires_no_mutation(self):
        session = Session()
        session.cap += 3
        result = DG.ensure_slots(session, need=3)
        self.assertTrue(result["ok"])
        self.assertEqual([cmd for cmd, _ in session.calls], [11000])

    def test_success_requires_preview_correct_list_and_exact_remaining_roster(self):
        session = Session()
        result = DG.ensure_slots(session, need=3)
        self.assertTrue(result["ok"], result)
        self.assertEqual(result["freed"], 15)
        sent = next(values for cmd, values in session.calls if cmd == 11076)
        self.assertEqual(set(sent), {"list"})
        self.assertEqual(len(sent["list"]), 15)
        self.assertTrue(any(row["star"] == 13 for row in session.heroes))
        self.assertEqual(len(session.heroes), 16)

    def test_preview_rejection_missing_or_corrupt_never_executes(self):
        for reply in (None, {}, {"code": 0}, {"code": True}, {"code": 1, "list": []},
                      {"code": 1, "list": [1], "_trailing": 4},
                      {"code": 1, "msg": "", "list": [1]},
                      {"code": 1, "msg": "", "list": [{"id": True, "num": 1}]},
                      {"code": 1, "msg": "", "list": [{"id": 1, "num": -1}]},
                      {"code": 1, "msg": "", "list": [{"id": 1, "num": 1}], "_trailing": 0}):
            session = Session()
            session.preview = reply
            with self.subTest(reply=reply):
                result = DG.ensure_slots(session, need=3)
                self.assertFalse(result["ok"])
                self.assertNotIn(11076, [cmd for cmd, _ in session.calls])

    def test_preview_roster_change_prevents_execution(self):
        session = Session()
        session.change_preview = True
        result = DG.ensure_slots(session, need=3)
        self.assertFalse(result["ok"])
        self.assertNotIn(11076, [cmd for cmd, _ in session.calls])

    def test_server_order_changes_do_not_invalidate_identical_partner_content(self):
        session = Session()
        original = session.send
        def send(cmd, values=None, **options):
            result = original(cmd, values, **options)
            if cmd == 11075:
                session.heroes.reverse()
            return result
        session.send = send
        result = DG.ensure_slots(session, need=3)
        self.assertTrue(result["ok"], result)
        preflight = next(row for row in result["records"] if row.get("phase") == "preflight")
        self.assertTrue(preflight["orderChanged"])
        self.assertEqual(preflight["changedPartners"], [])

    def test_acceptance_without_actual_removal_never_counts_or_retries(self):
        session = Session()
        session.remove = False
        result = DG.ensure_slots(session, need=3)
        self.assertFalse(result["ok"])
        self.assertEqual(result["freed"], 0)
        self.assertEqual([cmd for cmd, _ in session.calls].count(11076), 1)

    def test_unknown_or_wrong_ack_stops_without_retry(self):
        for ack in ({}, {"code": 1, "list": []}, {"code": True, "list": []}):
            session = Session()
            session.ack = ack
            with self.subTest(ack=ack):
                result = DG.ensure_slots(session, need=3)
                self.assertFalse(result["ok"])
                self.assertEqual(result["freed"], 0)
                self.assertEqual([cmd for cmd, _ in session.calls].count(11076), 1)

    def test_insufficient_safe_candidates_does_not_authorize_recruit(self):
        session = Session()
        session.heroes = [hero(i) for i in range(1, 13)]
        session.cap = 12
        result = DG.ensure_slots(session, need=3)
        self.assertFalse(result["ok"])
        self.assertEqual(result["freed"], 2)
        self.assertNotIn(23201, [cmd for cmd, _ in session.calls])

    def test_dry_never_previews_or_removes(self):
        session = Session()
        result = DG.ensure_slots(session, need=3, dry=True)
        self.assertEqual(result["freed"], 0)
        self.assertNotIn(11076, [cmd for cmd, _ in session.calls])

    def test_zero_round_budget_does_not_sacrifice(self):
        session = Session()
        result = DG.ensure_slots(session, need=3, max_rounds=0)
        self.assertFalse(result["ok"])
        self.assertEqual([cmd for cmd, _ in session.calls], [11000])

    def test_direct_zero_round_budget_does_not_query_or_delete(self):
        session = Session()
        result = DG.sacrifice(session, rounds=0)
        self.assertEqual(result["freed"], 0)
        self.assertEqual(session.calls, [])

    def test_bad_direct_budgets_never_query_or_delete(self):
        for changes in ({"rounds": True}, {"rounds": -1}, {"rounds": 100},
                        {"rounds": "1"}, {"dry": "false"}):
            session = Session()
            result = DG.sacrifice(session, **changes)
            self.assertFalse(result["ok"])
            self.assertEqual(session.calls, [])

    def test_same_client_replaced_socket_after_preview_never_deletes(self):
        session = Session()
        session.cli.sock = object()
        original = session.send
        def send(command, values=None, **options):
            result = original(command, values, **options)
            if command == 11075:
                session.cli.sock = object()
            return result
        session.send = send
        result = DG.ensure_slots(session, need=3)
        self.assertFalse(result["ok"])
        self.assertNotIn(11076, [cmd for cmd, _ in session.calls])

    def test_write_exception_retains_attempt_and_unknown_without_replay(self):
        session = Session()
        original = session.send
        def send(command, values=None, **options):
            if command == 11076:
                session.calls.append((command, copy.deepcopy(values)))
                raise OSError("fixture")
            return original(command, values, **options)
        session.send = send
        result = DG.ensure_slots(session, need=3)
        self.assertFalse(result["ok"])
        self.assertTrue(result["unknownWrite"])
        self.assertEqual(result["freed"], 0)
        attempts = [row for row in result["records"] if row.get("cmd") == 11076]
        self.assertEqual(len(attempts), 1)
        self.assertIsNone(attempts[0]["reply"])

    def test_second_batch_failure_keeps_first_independent_removal(self):
        session = Session()
        original = session.send
        previews = []
        def send(command, values=None, **options):
            if command == 11075:
                previews.append(1)
                if len(previews) == 2:
                    raise OSError("fixture")
            return original(command, values, **options)
        session.send = send
        result = DG.ensure_slots(session, need=20)
        self.assertFalse(result["ok"])
        self.assertEqual(result["freed"], 15)
        self.assertFalse(result["unknownWrite"])
        self.assertEqual([cmd for cmd, _ in session.calls].count(11076), 1)
        self.assertTrue(any(row.get("phase") == "independentConfirmation" for row in result["records"]))

    def test_role_day_or_stop_change_during_write_does_not_count_or_continue(self):
        for change in ("role", "day", "stop", "transport"):
            session = Session()
            session.bot = SimpleNamespace(cli=session.cli, role={"rid": 1, "srv_id": "fixture"})
            now, stopped = [1793224800], [False]
            session.cli.now = lambda: now[0]
            original = session.send
            def send(command, values=None, **options):
                value = original(command, values, **options)
                if command == 11076:
                    if change == "role":
                        session.bot.role["rid"] = 2
                    elif change == "day":
                        now[0] += 86400
                    elif change == "stop":
                        stopped[0] = True
                    else:
                        session.cli._transport_err = "fixture"
                return value
            session.send = send
            result = DG.sacrifice(session, rounds=2, stop=lambda: stopped[0])
            self.assertFalse(result["ok"], change)
            self.assertTrue(result["unknownWrite"])
            self.assertEqual(result["freed"], 0)
            self.assertEqual([cmd for cmd, _ in session.calls].count(11076), 1)

    def test_cancel_before_start_and_after_preview_prevents_deletion(self):
        session = Session()
        with self.assertRaises(RuntimeError):
            DG.ensure_slots(session, need=3, stop=lambda: True)
        self.assertEqual(session.calls, [])
        result = DG.ensure_slots(session, need=3, stop=lambda: any(cmd == 11075 for cmd, _ in session.calls))
        self.assertFalse(result["ok"])
        self.assertNotIn(11076, [cmd for cmd, _ in session.calls])

    def test_registered_recruit_does_not_report_insufficient_slots_as_success(self):
        import task_feature as TF
        import task_runner as TR
        session = Session()
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(DG, "ensure_slots", return_value={"ok": False, "msg": "No safe candidates"}):
            result = TR._mk_recruit().run(SimpleNamespace(cli=session.cli), {
                "params": {"recruit": {"high_times": 1, "normal_times": 2}},
                "log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertNotIn(23201, [cmd for cmd, _ in session.calls])


if __name__ == "__main__":
    unittest.main()
