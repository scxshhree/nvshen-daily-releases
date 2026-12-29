"""Scoped reward validation fixtures. No game network or saved-account access."""

from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import nvshen_bot as NB
import task_runner as TR


class RewardRuntimeTests(unittest.TestCase):
    def drama(self, initial=None, progress=None, replies=(), snapshots=(), ctx=None,
              plan=None):
        if initial is None:
            initial = {"list": []}
        if progress is None:
            progress = {"max_dun_id": 10100}
        calls = []
        mutations = iter(replies)
        snapshots = iter([initial] + list(snapshots))

        def ask(cli, cmd, values=None, **kwargs):
            calls.append(cmd)
            value = progress if cmd == 13000 else next(mutations)
            if isinstance(value, Exception):
                raise value
            return value

        with patch.object(TR, "state", side_effect=lambda *a, **k: next(snapshots)), \
                patch.object(TR, "ask", side_effect=ask), \
                patch.object(NB, "plan_drama_reward", return_value=plan or [
                    (13009, {"id": 1}, "fixture reward")]):
            result = TR._mk_dramabox().run(SimpleNamespace(cli=object()), ctx or {})
        return result, calls

    def activity(self, details, replies=(), initial=None, ctx=None, summary=None):
        initial = {"holiday_list": [{"bid": 1}]} if initial is None else initial
        if summary is None:
            summary = {"holiday_list": [
                {"bid": row["bid"], "can_get_num": 1}
                for row in initial["holiday_list"]]}
        details = {bid: iter(values) for bid, values in details.items()}
        replies = iter(replies)
        calls = []

        def probe(cli, cmd, values=None, **kwargs):
            calls.append((cmd, values))
            data = next(details[values["bid"]])
            if isinstance(data, Exception):
                raise data
            return [] if data is None else [(cmd, data)]

        def ask(cli, cmd, values=None, **kwargs):
            calls.append((cmd, values))
            value = next(replies)
            if isinstance(value, Exception):
                raise value
            return value

        with patch.object(TR, "state", side_effect=lambda cli, cmd:
                          initial if cmd == 16601 else summary), \
                patch.object(TR, "probe_cmd", side_effect=probe), \
                patch.object(TR, "ask", side_effect=ask), \
                patch.object(TR.time, "sleep"):
            result = TR._mk_actclaim().run(SimpleNamespace(cli=object()), ctx or {})
        return result, calls

    def detail(self, bid=1, finish=1, status=1):
        return {"bid": bid, "finish": finish,
                "aim_list": [{"aim": 7, "status": status}]}

    def test_drama_missing_progress_does_not_plan_or_claim(self):
        result, calls = self.drama(progress={})
        self.assertFalse(result.ok)
        self.assertEqual(calls, [13000])

    def test_drama_corrupt_claim_list_does_not_send(self):
        result, calls = self.drama(initial={"list": [], "_dec_err": "truncated"})
        self.assertFalse(result.ok)
        self.assertEqual(calls, [])

    def test_drama_rejected_claim_is_failure(self):
        result, calls = self.drama(replies=[{"code": 0, "id": 1}],
                                  snapshots=[{"list": []}])
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(calls.count(13009), 1)

    def test_drama_success_requires_matching_ack_and_list_recheck(self):
        result, _ = self.drama(replies=[{"code": 1, "id": 1}],
                               snapshots=[{"list": [{"id": 1}]}])
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)

    def test_drama_unchanged_claim_list_is_not_a_confirmed_reward(self):
        result, _ = self.drama(replies=[{"code": 1, "id": 1}],
                               snapshots=[{"list": []}])
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)

    def test_drama_wrong_ack_identity_is_not_confirmed(self):
        result, _ = self.drama(replies=[{"code": 1, "id": 2}],
                               snapshots=[{"list": [{"id": 1}]}])
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)

    def test_drama_unknown_result_prevents_remaining_claims_and_replay(self):
        plan = [(13009, {"id": 1}, "first"), (13009, {"id": 2}, "second")]
        result, calls = self.drama(replies=[None], plan=plan)
        self.assertFalse(result.ok)
        self.assertEqual(calls.count(13009), 1)

    def test_drama_partial_failure_preserves_confirmed_count(self):
        plan = [(13009, {"id": 1}, "first"), (13009, {"id": 2}, "second")]
        result, _ = self.drama(
            replies=[{"code": 1, "id": 1}, {"code": 0, "id": 2}],
            snapshots=[{"list": [{"id": 1}]}], plan=plan)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)

    def test_drama_partial_send_exception_preserves_confirmed_count(self):
        plan = [(13009, {"id": 1}, "first"), (13009, {"id": 2}, "second")]
        result, calls = self.drama(
            replies=[{"code": 1, "id": 1}, OSError("partial send")],
            snapshots=[{"list": [{"id": 1}]}], plan=plan)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(calls.count(13009), 2)

    def test_drama_dry_run_never_claims(self):
        result, calls = self.drama(ctx={"params": {"dramabox": {"dry_run": True}}})
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual(calls, [13000])

    def test_drama_cancel_before_query_sends_nothing(self):
        with patch.object(TR, "state") as state, patch.object(TR, "ask") as ask:
            result = TR._mk_dramabox().run(object(), {"stop": lambda: True})
        self.assertFalse(result.ok)
        state.assert_not_called()
        ask.assert_not_called()

    def test_legacy_drama_planner_refuses_unknown_progress(self):
        with self.assertRaises(ValueError):
            NB.plan_drama_reward({"list": []})

    def test_activity_missing_detail_is_failure_not_idle(self):
        result, calls = self.activity({1: [None]})
        self.assertFalse(result.ok)
        self.assertFalse(result.idle)
        self.assertNotIn(16604, [cmd for cmd, _ in calls])

    def test_activity_wrong_bid_or_corrupt_detail_never_claims(self):
        for reply in (self.detail(bid=2),
                      dict(self.detail(), _dec_err="truncated"),
                      {"bid": 1, "finish": 1}):
            with self.subTest(reply=reply):
                result, calls = self.activity({1: [reply]})
                self.assertFalse(result.ok)
                self.assertNotIn(16604, [cmd for cmd, _ in calls])

    def test_activity_purchase_gated_fund_never_claims(self):
        result, calls = self.activity({1: [self.detail(finish=0)]})
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual([cmd for cmd, _ in calls], [16603])

    def test_activity_confirmed_claim_requires_independent_status_two(self):
        result, calls = self.activity(
            {1: [self.detail(), self.detail(status=2)]}, [{"code": 1}])
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual([cmd for cmd, _ in calls], [16603, 16604, 16603])

    def test_activity_unchanged_or_missing_recheck_is_failure(self):
        for after in (None, self.detail()):
            with self.subTest(after=after):
                result, _ = self.activity({1: [self.detail(), after]}, [{"code": 1}])
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)

    def test_activity_rejected_claim_is_not_unconditional_success(self):
        result, calls = self.activity({1: [self.detail()]}, [{"code": 0}])
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual([cmd for cmd, _ in calls].count(16604), 1)

    def test_activity_unknown_result_does_not_send_next_claim(self):
        first = self.detail()
        first["aim_list"].append({"aim": 8, "status": 1})
        result, calls = self.activity({1: [first]}, [None])
        self.assertFalse(result.ok)
        self.assertEqual([cmd for cmd, _ in calls].count(16604), 1)

    def test_activity_scan_failure_does_not_erase_other_confirmed_claim(self):
        result, _ = self.activity(
            {1: [None], 2: [self.detail(bid=2), self.detail(bid=2, status=2)]},
            [{"code": 1}], {"holiday_list": [{"bid": 1}, {"bid": 2}]})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)

    def test_activity_scan_exception_does_not_erase_other_confirmed_claim(self):
        result, _ = self.activity(
            {1: [OSError("read")],
             2: [self.detail(bid=2), self.detail(bid=2, status=2)]},
            [{"code": 1}], {"holiday_list": [{"bid": 1}, {"bid": 2}]})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)

    def test_activity_partial_send_exception_preserves_confirmed_count(self):
        before, after = self.detail(), self.detail(status=2)
        before["aim_list"].append({"aim": 8, "status": 1})
        after["aim_list"].append({"aim": 8, "status": 1})
        result, calls = self.activity(
            {1: [before, after]}, [{"code": 1}, OSError("partial send")])
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual([cmd for cmd, _ in calls].count(16604), 2)

    def test_activity_empty_list_is_valid_idle(self):
        result, calls = self.activity({}, initial={"holiday_list": []})
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(calls, [])

    def test_activity_summary_zero_does_not_hide_unadvertised_reward(self):
        result, calls = self.activity(
            {1: [self.detail(), self.detail(status=2)]}, [{"code": 1}],
            summary={"holiday_list": [{"bid": 1, "can_get_num": 0}]})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual([cmd for cmd, _ in calls], [16603, 16604, 16603])

    def test_activity_partial_summary_prioritizes_but_does_not_exclude(self):
        result, calls = self.activity(
            {1: [self.detail(finish=0)], 2: [self.detail(bid=2, finish=0)]},
            initial={"holiday_list": [{"bid": 1}, {"bid": 2}]},
            summary={"holiday_list": [{"bid": 2, "can_get_num": 1}]})
        self.assertTrue(result.ok)
        self.assertEqual([values["bid"] for cmd, values in calls], [2, 1])

    def test_activity_missing_or_bad_summary_is_failure(self):
        for summary in ({}, {"holiday_list": [{"bid": 1}]}):
            with self.subTest(summary=summary):
                result, calls = self.activity({}, summary=summary)
                self.assertFalse(result.ok)
                self.assertEqual(calls, [])

    def test_activity_unknown_advertised_identity_never_claims(self):
        result, calls = self.activity(
            {}, summary={"holiday_list": [{"bid": 2, "can_get_num": 1}]})
        self.assertFalse(result.ok)
        self.assertEqual(calls, [])

    def test_activity_zero_aim_is_valid_but_purchase_gate_still_applies(self):
        data = self.detail(finish=0)
        data["aim_list"][0]["aim"] = 0
        result, calls = self.activity({1: [data]})
        self.assertTrue(result.ok)
        self.assertEqual([cmd for cmd, _ in calls], [16603])

    def test_activity_zero_aim_can_be_independently_confirmed(self):
        before, after = self.detail(), self.detail(status=2)
        before["aim_list"][0]["aim"] = after["aim_list"][0]["aim"] = 0
        result, _ = self.activity({1: [before, after]}, [{"code": 1}])
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)

    def test_activity_duplicate_aim_is_still_a_failure(self):
        data = self.detail()
        data["aim_list"] *= 2
        result, calls = self.activity({1: [data]})
        self.assertFalse(result.ok)
        self.assertEqual([cmd for cmd, _ in calls], [16603])

    def test_activity_dry_run_queries_but_does_not_claim(self):
        result, calls = self.activity({1: [self.detail()]},
                                     ctx={"params": {"actclaim": {"dry_run": True}}})
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual([cmd for cmd, _ in calls], [16603])

    def test_activity_cancel_before_query_sends_nothing(self):
        with patch.object(TR, "state") as state:
            result = TR._mk_actclaim().run(object(), {"stop": lambda: True})
        self.assertFalse(result.ok)
        state.assert_not_called()


if __name__ == "__main__":
    unittest.main()
