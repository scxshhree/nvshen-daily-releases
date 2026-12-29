"""Legacy batch entry must not add writes or select stale/unbound accounts."""

from copy import deepcopy
import io
from types import SimpleNamespace
import threading
import unittest
from unittest.mock import Mock, patch

import account_dialog as AD
import fast_runner as F
import offline_login3 as OL
import task_config as TC
import task_runner as TR
from task_registry import Task, TaskResult


ROLE = {"rid": 42, "name": "FixtureMain", "srv_id": "ns_fixture", "lev": 100}
BINDING = {key: ROLE[key] for key in ("rid", "name", "srv_id")}
ACCOUNT = {"account": "fixture-account", "password": "fixture-password",
           "channel": "gjx", "enabled": True, "primary_role": BINDING}


class FastBatchTests(unittest.TestCase):
    def setUp(self):
        self.bot = SimpleNamespace(role=deepcopy(ROLE), cli=object(), close=Mock())
        self.pending = SimpleNamespace(close=Mock())
        self.login = SimpleNamespace(fetch_roles=Mock(return_value=[deepcopy(ROLE)]),
                                     connect=Mock(return_value=self.bot),
                                     _pending_cli=self.pending, last_error="")
        self.action = Mock(return_value=TaskResult(True, 0, "fixture", idle=True))
        self.tasks = {"resources": Task("resources", "Resources", "Resources", self.action),
                      "hangji": Task("hangji", "Idle reward", "Resources", self.action)}
        self.stack = []
        for target, name, value in (
                (OL, "OfflineLogin", Mock(return_value=self.login)),
                (TR, "build_tasks", Mock(side_effect=lambda: self.tasks)),
                (TR.Runner, "ensure_alive", Mock(return_value=True)),
                (TC, "load_params", Mock(return_value={})),
                (F, "pre_claim_idle", Mock(return_value={"ok": True}))):
            context = patch.object(target, name, value)
            context.start()
            self.addCleanup(context.stop)

    def run_one(self, keys=None, **kwargs):
        options = {"params": {}}
        options.update(kwargs)
        return F.run_account("fixture-account", "fixture-password", "gjx", "ns_fixture",
                             ["resources"] if keys is None else keys, **options)

    def test_readonly_batch_has_no_unselected_idle_preparation(self):
        report = self.run_one()
        self.assertTrue(report["ok"])
        F.pre_claim_idle.assert_not_called()
        self.action.assert_called_once()

    def test_zero_quick_batch_has_no_idle_claim_or_task_queries(self):
        from test_quick_battle_runtime import QuickGame
        import task_feature as TF
        game = QuickGame(2, 2)
        self.bot = game.bot
        self.bot.close = Mock()
        self.login.connect.return_value = self.bot
        self.tasks = {"fastcombat": TR._mk_fastcombat()}
        with patch.object(TF, "make_r", return_value=game):
            result = self.run_one(["fx_fast"], params={"fastcombat": {"times": 0}})
        self.assertTrue(result["ok"])
        self.assertEqual(game.calls, [])
        F.pre_claim_idle.assert_not_called()

    def test_explicit_idle_reward_is_not_duplicated_by_hidden_preparation(self):
        result = self.run_one(["hangji"])
        self.assertTrue(result["ok"])
        self.action.assert_called_once()
        F.pre_claim_idle.assert_not_called()

    def test_empty_batch_never_logs_in(self):
        result = self.run_one([])
        self.assertTrue(result["ok"])
        OL.OfflineLogin.assert_not_called()

    def test_stop_during_role_query_never_connects_and_closes_pending(self):
        stopped = threading.Event()
        def roles(server):
            stopped.set()
            return [deepcopy(ROLE)]
        self.login.fetch_roles.side_effect = roles
        result = self.run_one(stop_evt=stopped)
        self.assertTrue(result["cancelled"])
        self.login.connect.assert_not_called()
        self.pending.close.assert_called_once()
        F.pre_claim_idle.assert_not_called()

    def test_stop_during_connection_runs_no_tasks_and_closes_bot(self):
        stopped = threading.Event()
        def connect(role):
            stopped.set()
            return self.bot
        self.login.connect.side_effect = connect
        result = self.run_one(stop_evt=stopped)
        self.assertTrue(result["cancelled"])
        self.action.assert_not_called()
        F.pre_claim_idle.assert_not_called()
        self.bot.close.assert_called_once()

    def test_bad_params_do_not_load_saved_defaults_or_login(self):
        for value in (False, [], "", 0):
            OL.OfflineLogin.reset_mock()
            with self.subTest(value=value):
                result = self.run_one(params=value)
                self.assertFalse(result["ok"])
                OL.OfflineLogin.assert_not_called()
        TC.load_params.assert_not_called()

    def test_params_are_isolated_from_caller_and_other_runs(self):
        params = {"resources": {"nested": {"ids": [1]}}}
        def run(bot, ctx):
            ctx["params"]["resources"]["nested"]["ids"].append(2)
            return TaskResult(True, 0, idle=True)
        self.action.side_effect = run
        self.run_one(params=params)
        self.run_one(params=params)
        self.assertEqual(params["resources"]["nested"]["ids"], [1])

    def test_bound_main_must_match_fresh_identity_and_highest_level(self):
        for roles in ([dict(ROLE, rid=7)], [dict(ROLE, name="Alt")],
                      [dict(ROLE, srv_id="other")], [ROLE, ROLE],
                      [ROLE, dict(ROLE, rid=7, name="Higher", lev=101)]):
            self.login.fetch_roles.return_value = roles
            self.login.connect.reset_mock()
            result = self.run_one(role_binding=BINDING)
            self.assertFalse(result["ok"], roles)
            self.login.connect.assert_not_called()
        self.login.fetch_roles.return_value = [dict(ROLE, rid=7, name="Alt", lev=1), ROLE]
        result = self.run_one(role_binding=BINDING)
        self.assertTrue(result["ok"])
        self.assertEqual(self.login.connect.call_args.args[0], ROLE)

    def test_failed_connection_releases_pending(self):
        self.login.connect.side_effect = OSError("fixture")
        result = self.run_one()
        self.assertFalse(result["ok"])
        self.pending.close.assert_called_once()

    def test_partial_failure_stops_later_tasks_and_retains_original_proof(self):
        proof = [{"kind": "fixture", "unknownWrite": True}]
        expected = TaskResult(False, 2, "fixture partial unknown", proof)
        self.action.return_value = expected
        after = Mock(return_value=TaskResult(True, 1))
        self.tasks["after"] = Task("after", "Later task", "Daily", after)
        result = self.run_one(["resources", "after"])
        self.assertFalse(result["ok"])
        self.assertEqual(result["task_results"][0]["done"], 2)
        self.assertEqual(result["task_results"][0]["replies"], proof)
        self.assertEqual(result["task_results"][1]["done"], 0)
        self.assertTrue(result["task_results"][1]["skipped"])
        after.assert_not_called()

    def test_legacy_same_server_ambiguity_does_not_pick_first(self):
        self.login.fetch_roles.return_value = [ROLE, dict(ROLE, rid=7, name="Alt")]
        result = self.run_one()
        self.assertFalse(result["ok"])
        self.login.connect.assert_not_called()

    def test_changed_role_on_connection_is_rejected_before_tasks(self):
        self.bot.role["rid"] = 7
        result = self.run_one(role_binding=BINDING)
        self.assertFalse(result["ok"])
        self.action.assert_not_called()
        self.bot.close.assert_called_once()

    def test_cancelled_retry_does_not_open_a_second_login_or_connection(self):
        stopped = threading.Event()
        def roles(server):
            stopped.set()
            return []
        self.login.fetch_roles.side_effect = roles
        result = self.run_one(stop_evt=stopped)
        self.assertTrue(result["cancelled"])
        self.login.fetch_roles.assert_called_once()
        self.login.connect.assert_not_called()
        self.pending.close.assert_called_once()

    def test_invalid_parallel_same_connection_mode_never_logs_in(self):
        result = self.run_one(parallel_tasks=True)
        self.assertFalse(result["ok"])
        OL.OfflineLogin.assert_not_called()

    def test_unknown_result_is_failure_and_prevents_later_task(self):
        self.action.return_value = None
        result = self.run_one(["resources", "hangji"])
        self.assertFalse(result["ok"])
        self.action.assert_called_once()
        self.assertTrue(result["task_results"][1]["skipped"])


class SavedBatchTests(unittest.TestCase):
    def load(self, rows):
        with patch.object(AD, "load_accounts", return_value=rows):
            return F.load_saved_accounts()

    def test_saved_accounts_only_enabled_bound_mains_no_legacy_credentials(self):
        rows = [deepcopy(ACCOUNT), dict(ACCOUNT, enabled=False, account="disabled")]
        before = deepcopy(rows)
        result = self.load(rows)
        self.assertEqual(result, [ACCOUNT])
        result[0]["primary_role"]["name"] = "changed"
        self.assertEqual(rows, before)
        self.assertFalse(hasattr(F, "DEFAULT_ACC"))

    def test_invalid_saved_credentials_channel_or_binding_fail_closed(self):
        for key, value in (("password", ""), ("channel", "unknown"),
                           ("primary_role", None), ("primary_role", {}),
                           ("enabled", "true"), ("account", "")):
            with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                self.load([dict(ACCOUNT, **{key: value})])

    def test_duplicate_saved_account_is_not_silently_run_twice(self):
        with self.assertRaises(ValueError):
            self.load([ACCOUNT, deepcopy(ACCOUNT)])

    def test_run_all_accepts_saved_rows_and_forwards_exact_role_binding(self):
        with patch.object(F, "run_account", return_value={
                "account": ACCOUNT["account"], "ok": True}) as run:
            result = F.run_all([ACCOUNT], ["resources"], params={})
        self.assertEqual(result["ok_n"], 1)
        self.assertEqual(run.call_args.kwargs["role_binding"], BINDING)
        self.assertEqual(run.call_args.args[3], BINDING["srv_id"])

    def test_legacy_duplicate_queue_is_deduplicated_before_workers_start(self):
        row = ("fixture", "fixture", "gjx", "ns_fixture")
        with patch.object(F, "run_account", return_value={"account": "fixture", "ok": True}) as run:
            result = F.run_all([row, row], ["resources"])
        run.assert_called_once()
        self.assertEqual(len(result["results"]), 1)

    def test_conflicting_duplicate_and_bad_workers_start_no_sessions(self):
        row = ("fixture", "fixture", "gjx", "ns_fixture")
        with patch.object(F, "run_account") as run:
            with self.assertRaises(ValueError):
                F.run_all([row, ("fixture", "other", "h365", "ns_fixture")], ["resources"])
            for count in (0, -1, True, 13, "12"):
                with self.subTest(count=count), self.assertRaises(ValueError):
                    F.run_all([row], ["resources"], max_workers=count)
        run.assert_not_called()

    def test_twelve_workers_keep_original_params_and_bound_mains_isolated(self):
        barrier = threading.Barrier(12)
        seen, lock = [], threading.Lock()
        rows = [dict(ACCOUNT, account="fixture-" + str(index),
                     primary_role=dict(BINDING, rid=index + 1, name="Main" + str(index)))
                for index in range(12)]
        params = {"resources": {"nested": {"ids": []}}}
        def login(account, password, **kwargs):
            binding = next(row["primary_role"] for row in rows if row["account"] == account)
            role = dict(binding, lev=100)
            bot = SimpleNamespace(role=role, close=Mock(), cli=object())
            return SimpleNamespace(fetch_roles=lambda server: [role], connect=lambda role: bot)
        def action(bot, ctx):
            ctx["params"]["resources"]["nested"]["ids"].append(bot.role["rid"])
            barrier.wait(5)
            with lock:
                seen.append((bot.role["rid"], list(ctx["params"]["resources"]["nested"]["ids"])))
            return TaskResult(True, 0, idle=True)
        with patch.object(OL, "OfflineLogin", side_effect=login), \
                patch.object(TR, "build_tasks", return_value={
                    "resources": Task("resources", "Resources", "Resources", action)}), \
                patch.object(TR.Runner, "ensure_alive", return_value=True), \
                patch.object(F, "pre_claim_idle") as prepare:
            result = F.run_all(rows, ["resources"], params=params, max_workers=12)
        self.assertEqual(result["ok_n"], 12, result)
        self.assertEqual(len(seen), 12)
        self.assertTrue(all(values == [rid] for rid, values in seen))
        self.assertEqual(params["resources"]["nested"]["ids"], [])
        prepare.assert_not_called()

    def test_default_keys_include_idle_and_dispatch_without_duplicate_arena(self):
        self.assertIn("hangji", F.FAST_KEYS)
        self.assertIn("dispatch", F.FAST_KEYS)
        self.assertEqual(len(F.FAST_KEYS), len(set(F.FAST_KEYS)))
        self.assertNotIn("fx_fest", F.FAST_KEYS)

    def test_empty_or_malformed_store_never_falls_back_to_legacy_list(self):
        for rows in ([], {}, [None], [dict(ACCOUNT, enabled=False)]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                self.load(rows)


class BatchCLITests(unittest.TestCase):
    def setUp(self):
        context = patch.object(TC, "load_params", return_value={})
        context.start()
        self.addCleanup(context.stop)

    def main(self, arguments):
        with patch.object(F.sys, "argv", ["fast_runner.py", *arguments]), \
                patch("sys.stdout", new_callable=io.StringIO) as output:
            code = F.main()
        return code, output.getvalue()

    def test_default_cli_is_plan_only_with_frontend_names_and_no_credentials(self):
        with patch.object(AD, "load_accounts", return_value=[deepcopy(ACCOUNT)]), \
                patch.object(TR, "build_tasks", return_value={
                    "resources": Task("resources", "Resources", "Resources", Mock())}), \
                patch.object(F, "run_all") as run, patch.object(F, "turbo") as turbo:
            code, text = self.main(["--keys", "resources"])
        self.assertEqual(code, 0)
        self.assertIn("FixtureMain", text)
        self.assertIn("Resources", text)
        self.assertNotIn(ACCOUNT["account"], text)
        self.assertNotIn(ACCOUNT["password"], text)
        run.assert_not_called()
        turbo.assert_not_called()

    def test_explicit_cli_executes_saved_accounts_without_global_time_patches(self):
        with patch.object(AD, "load_accounts", return_value=[deepcopy(ACCOUNT)]), \
                patch.object(TR, "build_tasks", return_value={
                    "resources": Task("resources", "Resources", "Resources", Mock())}), \
                patch.object(F, "run_all", return_value={"ok_n": 1, "results": [{}], "fail": [], "secs": 1}) as run, \
                patch.object(F, "turbo") as turbo:
            code, text = self.main(["--execute", "--keys", "resources"])
        self.assertEqual(code, 0)
        self.assertEqual(run.call_args.args[0], [ACCOUNT])
        self.assertEqual(run.call_args.kwargs["max_workers"], 12)
        turbo.assert_not_called()

    def test_preset_is_in_memory_only_and_never_calls_disk_writing_apply(self):
        import daily_presets as DP
        with patch.object(AD, "load_accounts", return_value=[deepcopy(ACCOUNT)]), \
                patch.object(TR, "build_tasks", return_value={
                    "resources": Task("resources", "Resources", "Resources", Mock())}), \
                patch.object(DP, "get", return_value={
                    "tasks": ["resources"], "params": {"resources": {"dry_run": True}}}), \
                patch.object(DP, "apply") as apply, patch.object(F, "turbo"), \
                patch.object(F, "run_all", return_value={"ok_n": 0, "results": [], "fail": [], "secs": 0}) as run:
            self.main(["--execute", "--preset", "fixture"])
        apply.assert_not_called()
        self.assertTrue(run.call_args.kwargs["params"]["resources"]["dry_run"])

    def test_invalid_preset_fails_without_falling_back_to_default_tasks(self):
        import daily_presets as DP
        for preset in (None, {"tasks": []}, {"tasks": False}, {"tasks": "resources"}):
            with self.subTest(preset=preset), patch.object(DP, "get", return_value=preset), \
                    patch.object(F, "run_all") as run:
                code, _ = self.main(["--execute", "--preset", "missing"])
            self.assertEqual(code, 1)
            run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
