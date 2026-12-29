"""Daily recruitment deficits and cancellation, without live resource spending."""

from copy import deepcopy
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import daily_runtime as DR
import draw_guard as DG
import task_feature as TF
import task_runner as TR
from task_registry import Task, TaskResult


class RecruitSession:
    def __init__(self):
        self.cli = SimpleNamespace(sock=object())
        self.calls = []
        self.status = {"recruit_list": [
            {"group_id": gid, "draw_list": [
                {"times": 1, "kv_list": [{"key": 4, "val": 1}]}]}
            for gid in (100, 200, 300)]}
        self.reply = None
        self.after_send = lambda command: None

    def send(self, command, values=None, **kwargs):
        self.calls.append((command, deepcopy(values or {})))
        self.after_send(command)
        if command == 23200:
            return deepcopy(self.status)
        if command == 23201:
            if isinstance(self.reply, Exception):
                raise self.reply
            return deepcopy(self.reply if self.reply is not None else {
                "group_id": values["group_id"], "times": 1,
                "partner_bids": [{"partner_bid": 10101}]})
        raise AssertionError(command)


class RecruitBudgetTests(unittest.TestCase):
    def row(self, value=2, target=3, **options):
        return dict(finish=0, progress=[{"value": value, "target": target}], **options)

    def test_only_one_draw_planned_when_two_of_three_already_done(self):
        plan = DR.recruit_daily_plan(self.row())
        self.assertEqual(plan["limit"], 1)
        self.assertEqual(plan["planned"], {"high_times": 1, "normal_times": 0, "friend_times": 0})

    def test_configured_order_and_ceilings_are_preserved(self):
        configured = {"high_times": 0, "normal_times": 1, "friend_times": 3, "allow_gold": False}
        before = deepcopy(configured)
        plan = DR.recruit_daily_plan(self.row(value=1), configured)
        self.assertEqual(plan["planned"], {"high_times": 0, "normal_times": 1, "friend_times": 1})
        self.assertEqual(configured, before)
        self.assertEqual(DR.recruit_daily_plan(self.row(value=0, target=100))["limit"], 3)

    def test_zero_pool_budgets_stay_zero(self):
        plan = DR.recruit_daily_plan(self.row(), dict(high_times=0, normal_times=0, friend_times=0))
        self.assertEqual(plan["limit"], 0)

    def test_bad_or_ambiguous_progress_never_authorizes_draws(self):
        for row in (None, {}, {"finish": 1}, {"finish": True},
                    self.row(value=True), self.row(value=-1), self.row(target=0),
                    self.row(value=3), {"finish": 0, "progress": []},
                    {"finish": 0, "progress": self.row()["progress"] * 2}):
            with self.subTest(row=row), self.assertRaises(ValueError):
                DR.recruit_daily_plan(row)

    def test_invalid_budgets_are_not_coerced_or_expanded(self):
        for configured in ([], {"high_times": True}, {"normal_times": -1},
                           {"friend_times": 11}, {"high_times": "1"}):
            with self.subTest(configured=configured), self.assertRaises(ValueError):
                DR.recruit_daily_plan(self.row(), configured)

    def flow(self, row, params=None):
        observed = []
        task = Task("recruit", "招募", "fixture", lambda bot, ctx: (
            observed.append(deepcopy(ctx["params"]["recruit"])) or TaskResult(True, 1)))
        session = SimpleNamespace(cli=object())
        final = {"result": TaskResult(True), "before": {}, "after": {qid: {} for qid in TF.QUEST_ACT},
                 "pending": [], "chests": list(DR.TIERS), "errors": []}
        snapshot = {90003: dict(row, name="招募")} if row is not None else {}
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(DR, "daily_snapshot", return_value=snapshot), \
                patch.object(DR, "finish_daily", return_value=final), \
                patch.object(TR, "build_tasks", return_value={"recruit": task}), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            result = DR.run_daily_flow(SimpleNamespace(cli=session.cli), params=params, keys=["recruit"])
        return result, observed

    def test_real_daily_orchestrator_passes_only_deficit_without_saving_settings(self):
        params = {"recruit": {"high_times": 1, "normal_times": 2, "friend_times": 0, "allow_gold": False}}
        before = deepcopy(params)
        result, observed = self.flow(self.row(), params)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(observed, [{"high_times": 1, "normal_times": 0,
                                    "friend_times": 0, "allow_gold": False}])
        self.assertEqual(result.replies[0]["dailyPlan"]["limit"], 1)
        self.assertEqual(params, before)

    def test_missing_or_inconsistent_daily_progress_never_invokes_recruit(self):
        for row in (None, self.row(value=3), {"finish": 0, "progress": []}):
            result, observed = self.flow(row)
            self.assertFalse(result.ok)
            self.assertEqual(observed, [])

    def test_finished_daily_skips_recruit(self):
        for finish in (1, 2):
            result, observed = self.flow({"finish": finish, "progress": []})
            self.assertTrue(result.ok)
            self.assertEqual(observed, [])


class RecruitRuntimeTests(unittest.TestCase):
    def run_task(self, session, *, options=None, stop=None, guard=None):
        bot = SimpleNamespace(cli=session.cli, role={"rid": 1, "srv_id": "fixture", "name": "Fixture"})
        session.bot = bot
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(DG, "ensure_slots", guard or Mock(return_value={"ok": True})), \
                patch.object(TR.time, "sleep"):
            result = TR._mk_recruit().run(bot, {
                "params": {"recruit": {} if options is None else options},
                "stop": stop, "log": lambda _: None})
        return result

    def test_stop_before_start_does_not_query_slots_or_send(self):
        guard, session = Mock(return_value={"ok": True}), RecruitSession()
        result = self.run_task(session, stop=lambda: True, guard=guard)
        self.assertFalse(result.ok)
        guard.assert_not_called()
        self.assertEqual(session.calls, [])

    def test_stop_after_status_prevents_first_draw(self):
        session = RecruitSession()
        result = self.run_task(session, stop=lambda: any(cmd == 23200 for cmd, _ in session.calls))
        self.assertFalse(result.ok)
        self.assertEqual([cmd for cmd, _ in session.calls], [23200])

    def test_stop_after_first_confirmed_draw_keeps_count_and_does_not_send_second(self):
        session = RecruitSession()
        result = self.run_task(session, stop=lambda: any(cmd == 23201 for cmd, _ in session.calls))
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(sum(cmd == 23201 for cmd, _ in session.calls), 1)
        self.assertTrue(next(row for row in result.replies if row.get("cmd") == 23201)["confirmed"])

    def test_same_client_new_socket_or_role_change_after_status_prevents_draw(self):
        for change in ("socket", "client", "role", "transport"):
            session = RecruitSession()
            def mutate(command):
                if command != 23200:
                    return
                if change == "socket":
                    session.cli.sock = object()
                elif change == "client":
                    session.bot.cli = object()
                elif change == "role":
                    session.bot.role["rid"] = 2
                else:
                    session.cli._transport_err = "fixture"
            session.after_send = mutate
            with self.subTest(change=change):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertEqual([cmd for cmd, _ in session.calls], [23200])

    def test_connection_change_after_guard_prevents_first_draw(self):
        session = RecruitSession()
        def guard(*args, **kwargs):
            session.cli.sock = object()
            return {"ok": True}
        result = self.run_task(session, guard=guard)
        self.assertFalse(result.ok)
        self.assertEqual([cmd for cmd, _ in session.calls], [23200])

    def test_invalid_pool_never_invokes_slot_guard(self):
        session, guard = RecruitSession(), Mock(return_value={"ok": True})
        session.status = {}
        result = self.run_task(session, guard=guard)
        self.assertFalse(result.ok)
        guard.assert_not_called()

    def test_invalid_pool_with_real_full_roster_never_deletes_partners(self):
        from test_draw_guard import Session
        session = Session()
        original, before = session.send, deepcopy(session.heroes)
        def send(command, values=None, **options):
            if command == 23200:
                session.calls.append((command, {}))
                return {}
            return original(command, values, **options)
        session.send = send
        bot = SimpleNamespace(cli=session.cli, role={"rid": 1, "srv_id": "fixture", "name": "Fixture"})
        with patch.object(TF, "make_r", return_value=session), patch.object(TR.time, "sleep"):
            result = TR._mk_recruit().run(bot, {"log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertEqual(session.heroes, before)
        self.assertEqual([cmd for cmd, _ in session.calls], [23200])

    def test_unknown_send_preserves_attempt_and_never_tries_paid_fallback(self):
        for reply in ({}, {"_trailing": 1}, OSError("fixture"),
                      {"group_id": 300, "times": True, "partner_bids": [{"partner_bid": 1}]},
                      {"group_id": 100, "times": 1, "partner_bids": [{"partner_bid": 1}]},
                      {"group_id": 300, "times": 1, "partner_bids": []}):
            session = RecruitSession()
            session.reply = reply
            with self.subTest(reply=reply):
                result = self.run_task(session, options={"allow_gold": True})
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(sum(cmd == 23201 for cmd, _ in session.calls), 1)
                self.assertTrue(next(row for row in result.replies if row.get("cmd") == 23201)["requestAttempted"])

    def test_status_missing_duplicate_or_bad_free_count_never_draws(self):
        for value in ({}, {"recruit_list": []},
                      dict(RecruitSession().status, _trailing=0),
                      {"recruit_list": [None]},
                      {"recruit_list": RecruitSession().status["recruit_list"] * 2},
                      {"recruit_list": [{"group_id": 300, "draw_list": [
                          {"times": 1, "kv_list": [{"key": 4, "val": True}]}]}]}):
            session = RecruitSession()
            session.status = value
            with self.subTest(value=value):
                guard = Mock(return_value={"ok": True})
                result = self.run_task(session, guard=guard)
                self.assertFalse(result.ok)
                self.assertEqual([cmd for cmd, _ in session.calls], [23200])
                guard.assert_not_called()

    def test_invalid_options_never_query_or_sacrifice(self):
        for options in (False, [], "", 0, {"high_times": True}, {"normal_times": -1},
                        {"friend_times": 11}, {"allow_gold": "false"}, {"dry_run": 1}):
            session, guard = RecruitSession(), Mock(return_value={"ok": True})
            with self.subTest(options=options):
                result = self.run_task(session, options=options, guard=guard)
                self.assertFalse(result.ok)
                self.assertEqual(session.calls, [])
                guard.assert_not_called()

    def test_readonly_checks_state_and_slots_but_never_draws_or_sacrifices(self):
        session, guard = RecruitSession(), Mock(return_value={"ok": True})
        result = self.run_task(session, options={"dry_run": True}, guard=guard)
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.skipped)
        self.assertEqual(result.done, 0)
        self.assertTrue(guard.call_args.kwargs["dry"])
        self.assertEqual([cmd for cmd, _ in session.calls], [23200])

    def test_standalone_keeps_three_explicit_draws_and_free_first(self):
        session = RecruitSession()
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual([(values["group_id"], values["recruit_type"])
                          for cmd, values in session.calls if cmd == 23201],
                         [(300, 1), (100, 1), (100, 4)])


class DailyRecruitSession(RecruitSession):
    def __init__(self, value=2):
        super().__init__()
        self.value = value
        self.finish = 2 if value >= 3 else 0
        self.bot = SimpleNamespace(cli=self.cli, role={"rid": 1, "srv_id": "fixture", "name": "Fixture"})

    def send(self, command, values=None, **kwargs):
        if command == 10400:
            self.calls.append((command, deepcopy(values or {})))
            return {"quest_list": [
                {"id": qid, "finish": self.finish if qid == 90003 else 2,
                 "progress": [{"value": self.value, "target_val": 3}] if qid == 90003 else []}
                for qid in TF.QUEST_ACT]}
        if command == 20300:
            self.calls.append((command, {}))
            return {"activity_box": [{"activity": tier} for tier in DR.TIERS]}
        if command == 10406:
            self.calls.append((command, deepcopy(values)))
            if values != {"id": 90003} or self.value < 3:
                raise AssertionError("Unexpected daily submission")
            self.finish = 2
            return {"id": 90003, "flag": 1}
        reply = super().send(command, values, **kwargs)
        if command == 23201 and reply and reply.get("partner_bids"):
            self.value += 1
            self.finish = 1 if self.value >= 3 else 0
        return reply


class RegisteredRecruitFlowTests(unittest.TestCase):
    def run_flow(self, session, **params):
        guard = Mock(return_value={"ok": True})
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(DG, "ensure_slots", guard), \
                patch.object(TR.Runner, "ensure_alive", return_value=True), \
                patch.object(TR, "build_tasks", return_value={"recruit": TR._mk_recruit()}):
            result = DR.run_daily_flow(session.bot, params={"recruit": params}, keys=["recruit"])
        return result, guard

    def test_two_of_three_uses_real_registered_task_once_then_confirms_daily_submission(self):
        session = DailyRecruitSession()
        result, guard = self.run_flow(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(sum(cmd == 23201 for cmd, _ in session.calls), 1)
        self.assertEqual(guard.call_args.kwargs["need"], 1)
        self.assertEqual(session.value, 3)
        self.assertEqual(session.finish, 2)
        self.assertEqual(result.replies[0]["dailyPlan"]["limit"], 1)

    def test_unknown_first_draw_does_not_submit_or_draw_again(self):
        session = DailyRecruitSession()
        session.reply = {}
        result, _ = self.run_flow(session)
        self.assertFalse(result.ok)
        self.assertEqual(sum(cmd == 23201 for cmd, _ in session.calls), 1)
        self.assertNotIn(10406, [cmd for cmd, _ in session.calls])
        self.assertEqual(session.value, 2)

    def test_completed_daily_never_queries_slots_pool_or_draws(self):
        session = DailyRecruitSession(3)
        result, guard = self.run_flow(session)
        self.assertTrue(result.ok, result.detail)
        self.assertFalse({11000, 11075, 11076, 23200, 23201} & {cmd for cmd, _ in session.calls})
        guard.assert_not_called()

    def test_zero_configured_budget_never_frees_slots_or_draws_to_force_completion(self):
        session = DailyRecruitSession()
        result, guard = self.run_flow(session, high_times=0, normal_times=0, friend_times=0)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(DR.daily_outcome(result), "pending")
        final = next(row["finalization"] for row in result.replies if "finalization" in row)
        self.assertIn(90003, [row["id"] for row in final["pending"]])
        self.assertEqual(session.value, 2)
        self.assertNotIn(23201, [cmd for cmd, _ in session.calls])
        guard.assert_not_called()


class RecruitMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    connect_fixture = _Base.connect_fixture

    def test_actual_main_invalid_pool_full_roster_never_deletes_or_counts(self):
        from test_draw_guard import Session
        session = Session()
        original, before = session.send, deepcopy(session.heroes)
        def send(command, values=None, **options):
            if command == 23200:
                session.calls.append((command, {}))
                return {}
            return original(command, values, **options)
        session.send = send
        session.bot, self.bot.cli = self.bot, session.cli
        self.connect_fixture()
        results = []
        self.window.task_batch_finished.connect(lambda mode, value: results.append(value))
        with patch.object(TF, "make_r", return_value=session):
            self.assertTrue(self.window._start_worker(["recruit"], action="run", params={"recruit": {}}))
            self.spin(lambda: len(results) == 1)
        self.assertFalse(results[0]["recruit"].ok)
        self.assertEqual(results[0]["recruit"].done, 0)
        self.assertEqual(session.heroes, before)
        self.assertEqual([cmd for cmd, _ in session.calls], [23200])
        self.assertTrue(self.window.btn_start.isEnabled())
        self.assertFalse(self.window.worker.isRunning())


if __name__ == "__main__":
    unittest.main()
