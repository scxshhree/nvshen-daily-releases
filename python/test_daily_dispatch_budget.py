"""Daily deficit planning, with local real dispatch state transitions only."""

import copy
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import daily_runtime as DR
import daily_fixes as DF
import dispatch_run as D
import nvshen_bot as NB
import task_feature as TF
import task_runner as TR
from task_registry import Task, TaskResult
from test_dispatch_runtime import DispatchSession, order, partner


def daily_rows(value=2, target=3, finish=0):
    return [{"id": qid, "finish": finish if qid == 90020 else 2,
             "progress": [{"value": value, "target_val": target}] if qid == 90020 else []}
            for qid in TF.QUEST_ACT]


class DailyDispatchSession(DispatchSession):
    def __init__(self, value=2):
        super().__init__()
        self.daily_value = value
        self.daily_finish = 2 if value >= 3 else 0
        self.orders = [order(1), order(2), order(3)]
        self.roster = [partner(pid, camp=(pid - 1) % 5 + 1) for pid in range(1, 16)]

    def send(self, command, values=None, **kwargs):
        values = values or {}
        if command == 10400:
            self.calls.append((command, copy.deepcopy(values)))
            return {"quest_list": daily_rows(self.daily_value, finish=self.daily_finish)}
        if command == 20300:
            self.calls.append((command, copy.deepcopy(values)))
            return {"activity_box": [{"activity": tier} for tier in DR.TIERS]}
        if command == 10406:
            self.calls.append((command, copy.deepcopy(values)))
            if values != {"id": 90020} or self.daily_value < 3:
                raise AssertionError("Unexpected fixture daily submission")
            self.daily_finish = 2
            return {"id": 90020, "flag": 1}
        value = super().send(command, values, **kwargs)
        if command == 23802 and self.confirm_send and command not in self.overrides:
            self.daily_value += 1
            if self.daily_value >= 3:
                self.daily_finish = 1
        return value


class DailyDeficitTests(unittest.TestCase):
    def flow(self, session=None, params=None, task=None, keys=None):
        session = session or DailyDispatchSession()
        task = task or D._mk_dispatch2()
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(DF, "claim_idle", return_value={"ok": True, "msg": "Fixture preparation"}), \
                patch.object(TR, "build_tasks", return_value={"dispatch": task}), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            result = DR.run_daily_flow(
                session.bot, params=params or {}, keys=["dispatch"] if keys is None else keys,
                log=lambda _: None)
        return result, session

    def observed_limit(self, value, target=3, params=None, finish=0):
        session = DailyDispatchSession(value)
        session.send = Mock(side_effect=lambda command, values=None, **kwargs: (
            {"quest_list": daily_rows(value, target, finish)} if command == 10400
            else {"activity_box": [{"activity": tier} for tier in DR.TIERS]}))
        limits = []
        task = Task("dispatch", "派遣任務", "fixture", lambda bot, ctx: (
            limits.append(ctx["params"].get("dispatch", {}).get("max_orders", 3)) or TaskResult(True, 0)))
        result, _ = self.flow(session, params=params, task=task)
        return limits, result

    def test_two_of_three_caps_next_run_at_one(self):
        limits, result = self.observed_limit(2)
        self.assertEqual(limits, [1])
        row = next(row for row in result.replies if row.get("key") == "dispatch")
        self.assertEqual(row["dailyPlan"]["remaining"], 1)

    def test_one_of_three_caps_next_run_at_two(self):
        self.assertEqual(self.observed_limit(1)[0], [2])

    def test_zero_progress_never_expands_beyond_configured_limit(self):
        self.assertEqual(self.observed_limit(0, params={"dispatch": {"max_orders": 1}})[0], [1])

    def test_large_target_never_expands_daily_limit(self):
        self.assertEqual(self.observed_limit(0, target=100)[0], [3])

    def test_zero_limit_stays_zero(self):
        self.assertEqual(self.observed_limit(2, params={"dispatch": {"max_orders": 0}})[0], [0])

    def test_short_profile_respects_saved_zero_order_and_refresh_budgets(self):
        saved = {"dispatch": {"max_orders": 0, "refresh_max": 0, "stop_on_coin": True}}
        before = copy.deepcopy(saved)
        _, params = DR.simple_daily_profile(saved, dispatch_refresh_diamonds=False)
        self.assertEqual(params["dispatch"]["max_orders"], 0)
        self.assertEqual(params["dispatch"]["refresh_max"], 0)
        self.assertTrue(params["dispatch"]["stop_on_coin"])
        self.assertEqual(saved, before)

    def test_finished_objective_never_runs_the_dispatch_planner(self):
        for finish in (1, 2):
            with self.subTest(finish=finish):
                self.assertEqual(self.observed_limit(3, finish=finish)[0], [])

    def test_reached_counter_without_finished_flag_does_not_send_more(self):
        limits, result = self.observed_limit(3, finish=0)
        self.assertEqual(limits, [])
        self.assertFalse(result.ok)
        self.assertIn("未达标", result.detail)

    def test_caller_settings_and_refresh_ceiling_remain_unchanged(self):
        params = {"dispatch": {"max_orders": 3, "refresh_max": 0, "stop_on_coin": True,
                               "quality_min": 2, "only_diamond": True}}
        before = copy.deepcopy(params)
        self.assertEqual(self.observed_limit(2, params=params)[0], [1])
        self.assertEqual(params, before)

    def test_invalid_or_ambiguous_progress_never_runs_dispatch(self):
        for progress in ([], [{"value": True, "target_val": 3}],
                         [{"value": 2, "target_val": False}],
                         [{"value": -1, "target_val": 3}],
                         [{"value": 2, "target_val": 0}],
                         [{"value": 2, "target_val": 3}] * 2):
            with self.subTest(progress=progress):
                session = DailyDispatchSession()
                raw = daily_rows()
                next(row for row in raw if row["id"] == 90020)["progress"] = progress
                session.send = Mock(side_effect=lambda command, *a, **kw: (
                    {"quest_list": raw} if command == 10400
                    else {"activity_box": [{"activity": tier} for tier in DR.TIERS]}))
                task = Task("dispatch", "派遣任務", "fixture", Mock(return_value=TaskResult(True)))
                try:
                    result, _ = self.flow(session, task=task)
                except RuntimeError:
                    pass
                else:
                    self.assertFalse(result.ok)
                task.run.assert_not_called()

    def test_missing_daily_objective_never_runs_dispatch(self):
        session = DailyDispatchSession()
        raw = [row for row in daily_rows() if row["id"] != 90020]
        session.send = Mock(side_effect=lambda command, *a, **kw: (
            {"quest_list": raw} if command == 10400
            else {"activity_box": [{"activity": tier} for tier in DR.TIERS]}))
        task = Task("dispatch", "派遣任務", "fixture", Mock(return_value=TaskResult(True)))
        result, _ = self.flow(session, task=task)
        self.assertFalse(result.ok)
        task.run.assert_not_called()

    def test_partial_real_dispatch_path_sends_exactly_one_and_submits_daily(self):
        result, session = self.flow()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(session.commands().count(23802), 1)
        self.assertNotIn(23804, session.commands())
        self.assertEqual(session.daily_value, 3)
        self.assertEqual(session.daily_finish, 2)
        self.assertEqual(sum(row["status"] == 1 for row in session.orders), 2)

    def test_unknown_send_is_not_replayed_or_refreshed(self):
        session = DailyDispatchSession()
        session.overrides[23802] = None
        result, _ = self.flow(session)
        self.assertFalse(result.ok)
        self.assertEqual(session.commands().count(23802), 1)
        self.assertNotIn(23804, session.commands())
        self.assertEqual(session.daily_value, 2)

    def test_repeat_completed_flow_only_checks_rewards_never_dispatches_or_refreshes(self):
        result, session = self.flow(DailyDispatchSession(3))
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(session.commands().count(23800), 1)
        self.assertFalse({23806, 23802, 23804, 11000} & set(session.commands()))

    def test_daily_maintenance_runs_even_after_activity_objective_completed(self):
        session = DailyDispatchSession(3)
        calls = []
        task = Task("dispatch", "派遣任務", "fixture",
                    lambda bot, ctx: (calls.append(ctx["params"]["dispatch"]) or TaskResult(True, 0)))
        _, params = DR.simple_daily_profile()
        result, _ = self.flow(session, params=params, task=task)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(len(calls), 1)
        self.assertTrue(calls[0]["maintenance"])
        self.assertEqual(calls[0]["options"]["max_orders"], 100)
        self.assertTrue(calls[0]["options"]["idle_enabled"])

    def test_manual_dispatch_entry_keeps_its_explicit_order_limit(self):
        session = DailyDispatchSession()
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(DF, "claim_idle", return_value={"ok": True}), \
                patch.object(D, "dispatch_run", return_value={
                    "ok": True, "sent": 3, "msg": "Fixture dispatch", "idle": False}) as run:
            D._mk_dispatch2().run(session.bot, {"params": {"dispatch": {"max_orders": 3}}})
        self.assertEqual(run.call_args.kwargs["max_orders"], 3)


class DailySnapshotTests(unittest.TestCase):
    def read(self, reply):
        return DR.daily_snapshot(SimpleNamespace(send=lambda *a, **kw: copy.deepcopy(reply)))

    def test_known_snapshot_survives_real_codec_roundtrip(self):
        import json
        from pathlib import Path
        codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        raw = codec.enc_fields(codec.recv["10400"], {"quest_list": daily_rows()})
        decoded = codec.decode(10400, raw)
        value = self.read(decoded)
        self.assertEqual(value[90020]["progress"], [{"value": 2, "target": 3}])
        self.assertEqual(codec.enc_fields(codec.recv["10400"], decoded), raw)

    def test_duplicate_objective_is_not_overwritten(self):
        rows = daily_rows()
        rows.append(dict(next(row for row in rows if row["id"] == 90020), finish=2))
        with self.assertRaises(RuntimeError):
            self.read({"quest_list": rows})

    def test_corrupt_frames_and_boolean_finish_are_rejected(self):
        for value in ({"quest_list": daily_rows(), "_trailing": 1},
                      {"quest_list": daily_rows(), "_dec_err": "fixture"},
                      {"quest_list": [{"id": 90020, "finish": True, "progress": []}]},
                      {"quest_list": [{"id": 90020, "finish": 7, "progress": []}]}):
            with self.subTest(value=value), self.assertRaises(RuntimeError):
                self.read(value)

    def test_non_object_rows_and_progress_are_rejected(self):
        for rows in ([None], [{"id": 90020, "finish": 0, "progress": [None]}],
                     [{"id": 90020, "finish": 0, "progress": "bad"}]):
            with self.subTest(rows=rows), self.assertRaises(RuntimeError):
                self.read({"quest_list": rows})

    def test_other_integer_quest_ids_do_not_hide_known_daily_rows(self):
        rows = daily_rows() + [{"id": 123456, "finish": 2, "progress": []}]
        self.assertEqual(set(self.read({"quest_list": rows})), set(TF.QUEST_ACT))


if __name__ == "__main__":
    unittest.main()
