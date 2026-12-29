"""Legacy entry parity using synthetic replies, never real account stores."""

import copy
import importlib.util
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import activity_rewards as AR
import battle_modes as BM
import nvshen_bot as NB
import task_config as TC
import task_runner as TR
from task_registry import Task, TaskResult
from test_activity_rewards import award, catalog, theme


def load_audit():
    path = Path(__file__).resolve().parents[1] / "tools" / "python_daily_audit.py"
    spec = importlib.util.spec_from_file_location("legacy_daily_audit", path)
    audit = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(audit)
    return audit


class Client:
    def __init__(self, replies):
        self.replies = {key: iter(values) for key, values in replies.items()}
        self.calls = []
        self.frames = []
        self.now = lambda: 100

    def send(self, cmd, values):
        self.calls.append((cmd, copy.deepcopy(values)))

    def pump(self, **options):
        cmd, values = self.calls[-1]
        key = (cmd, values["group_id"]) if "group_id" in values else cmd
        data = next(self.replies[key])
        if isinstance(data, Exception):
            raise data
        return [] if data is None else [(cmd, copy.deepcopy(data))]


def run(client, only, params=None, stop=None):
    return NB.run_daily(client, None, SimpleNamespace(
        only=only, task_params={} if params is None else params, stop=stop),
        lambda text: None)


class LegacyDailyTests(unittest.TestCase):
    def test_journal_legacy_entry_uses_ready_task_and_fresh_confirmation(self):
        import task_feature as TF
        row = {"id": 100, "finish": 1, "target_val": 1, "value": 1}
        before = {"period": 2, "cur_day": 1, "end_time": 2000000000,
                  "lev": 1, "exp": 0, "list": [row]}
        after = dict(before, list=[dict(row, finish=2)])
        client = Client({13604: [before, after], 13606: [{"code": 1, "msg": ""}]})
        with patch.object(TF.RShim, "MIN_GAP", 0):
            result = run(client, "7goal")["7goal"]
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(client.calls, [(13604, {}), (13606, {"id": 100}), (13604, {})])

    def test_journal_level_legacy_readonly_never_resubmits_claimed_ids(self):
        base = {"period": 2, "cur_day": 1, "end_time": 2000000000,
                "lev": 2, "exp": 70, "list": []}
        client = Client({13604: [base], 13607: [{"lev": 2, "reward_list": [{"id": 1}]}]})
        result = run(client, "7goallev", {"7goallev": {"dry_run": True}})["7goallev"]
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.skipped)
        self.assertEqual(result.replies[0]["remainingReady"], [2])
        self.assertEqual(client.calls, [(13604, {}), (13607, {})])

    def test_legacy_achievement_uses_real_claim_then_active_list_removal(self):
        import task_feature as TF
        client = Client({16400: [{"feat_list": [
            {"id": 10010, "finish": 1, "end_time": 0, "finish_time": 0, "progress": []}]},
            {"feat_list": []}], 16402: [{"code": 1, "msg": "", "id": 10010}]})
        with patch.object(TF.RShim, "MIN_GAP", 0):
            result = run(client, "feat")["feat"]
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(client.calls, [(16400, {}), (16402, {"id": 10010}), (16400, {})])

    def test_legacy_daily_task_alias_uses_readonly_without_submitting(self):
        client = Client({10400: [{"quest_list": [
            {"id": 90000, "finish": 1, "accept_time": 0, "progress": []}]}]})
        result = run(client, "mainquest", {"mainquest": {"dry_run": True}})["mainquest"]
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual(client.calls, [(10400, {})])

    def test_login_legacy_entry_uses_ready_two_not_locked_one_and_fresh_claimed_three(self):
        import task_feature as TF
        client = Client({21100: [
            {"type": 0, "status_list": [{"day": 1, "status": 2}, {"day": 2, "status": 1}]},
            {"type": 0, "status_list": [{"day": 1, "status": 3}, {"day": 2, "status": 1}]}],
            21101: [{"code": 1, "msg": "", "day": 1}]})
        with patch.object(TF.RShim, "MIN_GAP", 0):
            result = run(client, "7day")["7day"]
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(client.calls, [(21100, {}), (21101, {"day": 1}), (21100, {})])

    def test_month_legacy_entry_honors_readonly_setting(self):
        state = {f"card{card}_{field}": value for card in (1, 2)
                 for field, value in (("is_reward", 1), ("end_time", 2000000000),
                                      ("days", 0), ("acc", 100))}
        client = Client({16705: [state]})
        result = run(client, "yueka", {"yueka": {"dry_run": True}})["yueka"]
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual(client.calls, [(16705, {})])

    def test_daily_gift_legacy_entry_uses_ready_zero_and_independent_postquery(self):
        import task_feature as TF
        client = Client({21008: [{"status": 0}, {"status": 1}],
                         21009: [{"code": 1, "msg": ""}]})
        with patch.object(TF.RShim, "MIN_GAP", 0):
            result = run(client, "dailygift")["dailygift"]
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(client.calls, [(21008, {}), (21009, {}), (21008, {})])

    def test_daily_gift_legacy_readonly_setting_does_not_claim(self):
        client = Client({21008: [{"status": 0}]})
        result = run(client, "dailygift", {"dailygift": {"dry_run": True}})["dailygift"]
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual(client.calls, [(21008, {})])

    def test_daily_gift_legacy_entry_never_falls_back_to_cached_claimed_state(self):
        client = Client({21008: [None]})
        result = run(client, "dailygift")["dailygift"]
        self.assertFalse(result.ok)
        self.assertEqual(client.calls, [(21008, {})])

    def test_all_four_delegate_before_any_legacy_probe_or_plan(self):
        params = {"actclaim": {"dry_run": True}}
        stopped = lambda: False
        result = TaskResult(False, 2, "partial")
        tasks = {name: Task(name, name, "test", lambda *args: result)
                 for name in NB.VERIFIED_DAILY_TASKS}
        for task in tasks.values():
            task.run = Mock(return_value=result)
        client = Client({})
        with patch.object(TR, "build_tasks", return_value=tasks), \
                patch.object(TC, "load_params") as load:
            out = run(client, ",".join(sorted(NB.VERIFIED_DAILY_TASKS)), params, stopped)
        self.assertEqual(set(out), NB.VERIFIED_DAILY_TASKS)
        self.assertEqual(client.calls, [])
        self.assertTrue(all(value is result for value in out.values()))
        load.assert_not_called()
        for task in tasks.values():
            bot, context = task.run.call_args.args
            self.assertIs(bot.cli, client)
            self.assertIs(context["params"], params)
            self.assertIs(context["stop"], stopped)

    def test_unknown_task_rejected_before_any_request(self):
        client = Client({})
        with self.assertRaises(ValueError):
            run(client, "mail,typo")
        self.assertEqual(client.calls, [])

    def test_no_emulator_reconnect_or_mutation_retry_on_missing_reply(self):
        client = Client({16601: [None]})
        with patch.object(BM, "_auto_login") as login, \
                patch.object(BM.Bot, "ensure_conn") as reconnect:
            out = run(client, "ts")
        self.assertFalse(out["ts"].ok)
        self.assertEqual(client.calls, [(16601, {})])
        login.assert_not_called()
        reconnect.assert_not_called()

    def test_theme_uses_active_mapping_and_verifies_zero_id_free_gift(self):
        before = {"gift_list": [{"id": 0, "price": 0, "cnt": 0, "limit": 1}]}
        after = {"gift_list": [{"id": 0, "price": 0, "cnt": 1, "limit": 1}]}
        client = Client({
            16601: [catalog(theme())],
            (30400, 3): [{"end_time": 200}] * 3,
            (30401, 3): [{"partner_star": 5, "award_list": [award()]},
                         {"partner_star": 5, "award_list": [award(2)]}],
            (30402, 3): [{"code": 1}],
            (30416, 3): [before, after],
            (30417, 3): [{"code": 1}],
        })
        out = run(client, "ts")
        self.assertTrue(out["ts"].ok)
        self.assertEqual(out["ts"].done, 2)
        self.assertTrue(all(values.get("group_id") == 3
                            for cmd, values in client.calls if cmd != 16601))
        self.assertEqual(sum(cmd == 30417 for cmd, _ in client.calls), 1)

    def test_theme_dry_run_never_claims(self):
        client = Client({
            16601: [catalog(theme())], (30400, 3): [{"end_time": 200}],
            (30401, 3): [{"partner_star": 5, "award_list": [award()]}],
            (30416, 3): [{"gift_list": [{"id": 0, "price": 0, "cnt": 0, "limit": 1}]}],
        })
        out = run(client, "ts", {"ts": {"dry_run": True}})
        self.assertTrue(out["ts"].ok)
        self.assertTrue(out["ts"].skipped)
        self.assertFalse({30402, 30417} & {cmd for cmd, _ in client.calls})

    def test_bad_mapping_never_falls_back_to_guessed_groups(self):
        client = Client({16601: [catalog(theme())]})
        with patch.object(AR, "GROUPS_CFG", "does-not-exist.json"):
            out = run(client, "ts")
        self.assertFalse(out["ts"].ok)
        self.assertEqual(client.calls, [(16601, {})])

    def test_cancel_does_not_send_first_request(self):
        client = Client({})
        out = run(client, "ts", stop=lambda: True)
        self.assertFalse(out["ts"].ok)
        self.assertEqual(client.calls, [])

    def test_mail_already_claimed_never_mutates(self):
        client = Client({10800: [{"mail": [{
            "id": 1, "srv_id": "test", "status": 2, "has_items": 1}]}]})
        out = run(client, "mail")
        self.assertTrue(out["mail"].ok)
        self.assertEqual(out["mail"].done, 0)
        self.assertEqual(client.calls, [(10800, {})])

    def test_legacy_diagnostic_rejects_unverified_tasks_before_account_lookup(self):
        audit = load_audit()
        for tasks in ("", "arena", "mail,sign"):
            args = SimpleNamespace(
                tasks=tasks, legacy_daily=True, inspect="", legacy_requests=False)
            with self.subTest(tasks=tasks), patch.object(audit, "saved_account") as saved:
                with self.assertRaisesRegex(RuntimeError, "四个奖励任务"):
                    audit.run(args)
                saved.assert_not_called()


class AuditInspectionTests(unittest.TestCase):
    def test_missing_decode_or_trailing_data_is_not_valid_inspection(self):
        audit = load_audit()
        for data in (None, {"_dec_err": "truncated"}, {"_trailing": 2, "code": 1}):
            self.assertEqual(audit.numeric_summary(data), {"valid": False})

    def test_any_invalid_inspection_prevents_overall_pass(self):
        audit = load_audit()
        for field in ("inspections", "rewardInspections"):
            self.assertFalse(audit.inspections_confirmed({
                field: [{"command": 23900, "data": {"type": 3}},
                        {"command": 23902, "data": {"valid": False}}]}))
            self.assertFalse(audit.inspections_confirmed({
                field: [{"command": 23900}]}))

    def test_valid_or_no_requested_inspections_do_not_fail_tasks(self):
        audit = load_audit()
        self.assertTrue(audit.inspections_confirmed({}))
        self.assertTrue(audit.inspections_confirmed({
            "inspections": [{"data": {"type": 0}}],
            "rewardInspections": [{"data": {"reward_list": []}}]}))


if __name__ == "__main__":
    unittest.main()
