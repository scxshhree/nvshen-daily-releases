"""Native dating paths, finite quota, typed replies and no mutation replay."""

from copy import deepcopy
import importlib.util
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import date_runtime as D
import date_task
import date_tiers
import nvshen_bot as N
import task_feature as T


def value(fields):
    return {row["name"]: [] if row["type"] == "array" else "" if row["type"] == "string" else 0
            for row in fields}


class Game:
    def __init__(self, quota=5):
        self.codec = N.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        self.rules = D.load_rules()
        self.sock, self.cli = object(), self
        self.bot = SimpleNamespace(cli=self, role={"rid": 1, "srv_id": "fixture", "name": "Fixture"})
        self.timestamp = 1793181600
        self.info = value(self.codec.recv["11027"])
        self.info.update(partner_id=10512, plot_num=quota, max_times=5)
        self.heroes = [dict(value(self.codec.recv["11025"][-1]["fields"]),
                            partner_id=42, bid=10512, power=100)]
        self.calls, self.overrides = [], {}
        self.total = 0
        self.update = True
        self.on_send = lambda command: None

    def now(self):
        return self.timestamp

    def send(self, command, values=None, **kwargs):
        values = {} if values is None else values
        self.calls.append((command, deepcopy(values)))
        if command == 11025:
            reply = {"sort_type": 0, "num": 1000, "buy_num": 0, "partners": self.heroes}
        elif command == 11027:
            reply = self.info
        elif command == 11023:
            if self.update:
                self.info["plot_num"] -= 1
            reply = {"code": 1, "msg": "", "skip": values["skip"]}
        elif command == 11024:
            node = self.rules["plots"][str(values["plot_id"])][str(values["progress"])]
            self.total += node["point"]
            reply = {"code": 1, "msg": "", "add_point": node["point"], "total_point": self.total,
                     "rewards": [{"item_id": bid, "item_num": count} for bid, count in node["reward"]]}
        else:
            raise AssertionError("Unexpected date request")
        self.on_send(command)
        result = self.overrides.get(command, reply)
        if isinstance(result, Exception):
            raise result
        return deepcopy(result)

    def commands(self):
        return [command for command, _ in self.calls]


class DateTests(unittest.TestCase):
    def run_date(self, game, options=None, stop=None):
        return D.run_date(game, options, lambda _: None, stop)

    def test_export_exactly_matches_shipped_rules_and_real_source_hashes(self):
        path = Path(__file__).resolve().parents[1] / "tools/export_date_data.py"
        import sys
        with patch.object(sys, "path", [str(path.parent)] + sys.path):
            spec = importlib.util.spec_from_file_location("date_export_fixture", path)
            export = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(export)
            self.assertEqual(export.build_config(), D.load_rules())

    def test_all_existing_gui_tiers_are_complete_native_paths(self):
        rules = D.load_rules()
        for tier in date_tiers.load_tiers():
            ps, partner, tiers = D.plan({"tiers": [dict(tier, times=1)]}, rules)
            self.assertEqual(tiers[0]["diamonds"], tier["dia"])
            self.assertEqual(tiers[0]["path"], tier["path"])
        self.assertEqual(set(rules["partners"]), {str(bid) for bid in date_task.LOVE_BIDS})

    def test_default_103_and_104_paths_follow_branch_edges_not_numeric_all_nodes(self):
        rules = D.load_rules()
        _, _, tiers = D.plan({"plot": 104}, rules)
        self.assertEqual(tiers[0]["diamonds"], 200)
        self.assertNotEqual(tiers[0]["path"], list(range(1, 29)))
        self.assertEqual(tiers[0]["path"][-1], 28)
        self.assertEqual(tiers[0]["nodes"][-2:], [24, 28])

    def test_one_normal_date_requires_all_reward_nodes_and_fresh_quota(self):
        game = Game()
        result = self.run_date(game, {"times": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.commands(), [11025, 11027, 11027, 11023,
                                          11024, 11024, 11024, 11024, 11027])
        self.assertEqual([values["progress"] for cmd, values in game.calls if cmd == 11024],
                         [13, 21, 27, 40])
        self.assertEqual(result.replies[0]["nodeDiamonds"], 200)
        self.assertEqual(result.replies[0]["after"]["plot_num"], 4)
        self.assertTrue(result.replies[0]["runs"][0]["confirmed"])

    def test_only_remaining_quota_is_used_across_selected_tiers_in_original_order(self):
        game = Game(2)
        chosen = [dict(tier, times=1) for tier in date_tiers.load_tiers()
                  if tier["id"] in ("103_100", "104_200", "103_200")]
        result = self.run_date(game, {"tiers": chosen})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual([r["plot_id"] for c, r in game.calls if c == 11023],
                         [row["plot"] for row in chosen[:2]])
        self.assertEqual(game.info["plot_num"], 0)

    def test_zero_quota_never_probes_by_attempting_a_date(self):
        game = Game(0)
        result = self.run_date(game)
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertEqual(game.commands(), [11025, 11027])

    def test_empty_tier_selection_is_not_replaced_by_default_five_dates(self):
        game = Game()
        result = self.run_date(game, {"tiers": []})
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual(game.calls, [])

    def test_preview_queries_actual_quota_and_never_starts_or_claims(self):
        game = Game(3)
        result = self.run_date(game, {"dry_run": True})
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual(result.replies[0]["before"]["plot_num"], 3)
        self.assertEqual(game.commands(), [11025, 11027])

    def test_skip_mode_does_not_send_story_node_claims(self):
        game = Game()
        result = self.run_date(game, {"times": 1, "skip": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertNotIn(11024, game.commands())
        self.assertEqual(result.replies[0]["confirmedNodes"], [])

    def test_missing_preferred_partner_retains_legacy_owned_partner_fallback(self):
        game = Game()
        result = self.run_date(game, {"partner": 10503, "times": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["partner"], 10512)
        self.assertTrue(result.replies[0]["partnerFallback"])

    def test_auto_choice_and_valid_no_eligible_partners_remain_distinct(self):
        game = Game()
        game.heroes[0]["bid"] = 10503
        game.info["partner_id"] = 10503
        result = self.run_date(game, {"partner": 0, "times": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["partner"], 10503)
        game = Game()
        game.heroes[0]["bid"] = 1
        result = self.run_date(game)
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(game.commands(), [11025])

    def test_malformed_options_paths_and_income_fail_before_any_io(self):
        for options in (
                {"times": True}, {"times": 11}, {"plot": 999}, {"partner": True},
                {"partner": 42}, {"skip": "false"}, {"dry_run": 1}, {"tiers": "bad"},
                {"tiers": [{"plot": 103, "times": 1, "path": [1, 40]}]},
                {"tiers": [{"plot": 103, "times": 1, "path": [1, 1]}]},
                {"tiers": [{"plot": 103, "times": 1, "dia": 999}]},
                {"tiers": [{"plot": 103, "times": 1, "enabled": "false"}]}):
            game = Game()
            with self.subTest(options=options):
                self.assertFalse(self.run_date(game, options).ok)
                self.assertEqual(game.calls, [])

    def test_missing_malformed_or_wrong_identity_reads_never_start(self):
        for command, reply in ((11025, None), (11025, {}), (11027, None),
                                (11027, {}), (11027, dict(Game().info, partner_id=42)),
                                (11027, dict(Game().info, plot_num=6)),
                                (11027, dict(Game().info, _trailing=0))):
            game = Game()
            game.overrides[command] = reply
            with self.subTest(command=command, reply=reply):
                self.assertFalse(self.run_date(game).ok)
                self.assertNotIn(11023, game.commands())

    def test_start_missing_rejected_wrong_skip_and_send_exception_never_retry(self):
        for reply in (None, {"code": 0, "msg": "拒绝", "skip": 0},
                      {"code": 1, "msg": "", "skip": 1}, OSError("fixture")):
            game = Game()
            game.overrides[11023] = reply
            result = self.run_date(game)
            with self.subTest(reply=reply):
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(game.commands().count(11023), 1)
                self.assertNotIn(11024, game.commands())

    def test_node_missing_rejection_wrong_reward_and_zero_error_marker_stop_once(self):
        for reply in (None, {"code": 0, "msg": "", "add_point": 0, "total_point": 0, "rewards": []},
                      {"code": 1, "msg": "", "add_point": 100, "total_point": 100,
                       "rewards": [{"item_id": 3, "item_num": 999}]},
                      {"code": 1, "msg": "", "add_point": 100, "total_point": 100,
                       "rewards": [{"item_id": 1, "item_num": 10000, "_trailing": 0}]}):
            game = Game()
            game.overrides[11024] = reply
            result = self.run_date(game)
            with self.subTest(reply=reply):
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(game.commands().count(11023), 1)
                self.assertEqual(game.commands().count(11024), 1)

    def test_no_quota_change_after_valid_node_replies_is_not_a_completed_date(self):
        game = Game()
        game.update = False
        result = self.run_date(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(game.commands().count(11023), 1)
        self.assertEqual(result.replies[0]["nodeDiamonds"], 200)
        self.assertEqual(len(result.replies[0]["confirmedNodes"]), 4)

    def test_confirmed_previous_date_survives_second_date_unknown(self):
        game = Game()
        def fail_second(command):
            if command == 11023 and game.commands().count(11023) == 2:
                game.overrides[11023] = None
        game.on_send = fail_second
        result = self.run_date(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.commands().count(11023), 2)
        self.assertEqual(game.commands().count(11024), 4)

    def test_stop_before_first_request_and_after_start_do_not_continue_nodes(self):
        game = Game()
        result = self.run_date(game, stop=lambda: True)
        self.assertFalse(result.ok)
        self.assertEqual(game.calls, [])
        game = Game()
        stopped = [False]
        game.on_send = lambda c: stopped.__setitem__(0, True) if c == 11023 else None
        self.assertFalse(self.run_date(game, stop=lambda: stopped[0]).ok)
        self.assertNotIn(11024, game.commands())

    def test_socket_client_role_transport_and_day_changes_stop_after_current_request(self):
        for kind in ("socket", "client", "role", "transport", "day"):
            game = Game()
            def replace(command):
                if command != 11023:
                    return
                if kind == "socket":
                    game.sock = object()
                elif kind == "client":
                    game.bot.cli = object()
                elif kind == "role":
                    game.bot.role["rid"] = 2
                elif kind == "transport":
                    game._transport_err = "fixture"
                else:
                    game.timestamp += 86400
            game.on_send = replace
            result = self.run_date(game)
            with self.subTest(kind=kind):
                self.assertFalse(result.ok)
                self.assertNotIn(11024, game.commands())

    def test_registered_and_direct_entry_share_runtime_and_preserve_default(self):
        game = Game()
        with patch.object(T, "make_r", return_value=game):
            result = date_task._mk_date().run(game.bot, {"params": {"date": {"dry_run": True}}})
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertFalse(date_task._mk_date().default)

    def driver(self):
        import sys
        path = Path(__file__).resolve().parents[1] / "tools/run_date_session.py"
        with patch.object(sys, "path", [str(path.parent)] + sys.path):
            spec = importlib.util.spec_from_file_location("date_gui_driver_fixture", path)
            driver = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(driver)
        return driver

    def test_wire_guard_refuses_preview_mutations_wrong_paths_and_node_replay(self):
        driver, game = self.driver(), Game()
        options = {"times": 1, "skip": False}
        game.frames = []
        readonly = driver.DateGuard(options, 1, False)
        start = game.codec.body(11023, {"partner_bid": 10512, "plot_id": 103, "skip": 0})
        with self.assertRaises(PermissionError):
            readonly.check(game, 11023, start)
        guard = driver.DateGuard(options, 1, True)
        guard.check(game, 11025, game.codec.body(11025, {}))
        game.frames = [(11025, game.send(11025)), (11027, deepcopy(game.info))]
        guard.check(game, 11023, start)
        game.frames.append((11023, {"code": 1, "msg": "", "skip": 0}))
        for bad in (21, 99):
            with self.assertRaises(PermissionError):
                guard.check(game, 11024, game.codec.body(
                    11024, {"partner_bid": 10512, "plot_id": 103, "progress": bad}))
        first = game.codec.body(11024, {"partner_bid": 10512, "plot_id": 103, "progress": 13})
        guard.check(game, 11024, first)
        with self.assertRaises(PermissionError):
            guard.check(game, 11024, first)
        with self.assertRaises(PermissionError):
            guard.check(game, 11023, start)

    def test_diagnostic_budget_preserves_selected_tier_order_and_input(self):
        driver = self.driver()
        saved = {"tiers": [dict(tier, times=5) for tier in date_tiers.load_tiers()[:2]],
                 "skip": False}
        original = deepcopy(saved)
        bounded = driver.bounded_options(saved, 1, True)
        self.assertEqual(saved, original)
        self.assertEqual([row["times"] for row in bounded["tiers"]], [1, 0])
        self.assertEqual(bounded["tiers"][0]["path"], saved["tiers"][0]["path"])

    def test_release_inventories_embed_date_runtime_and_rules(self):
        import build_exe as B
        import build_release as R
        import candidate_entry
        self.assertIn("date_runtime", B.HIDDEN)
        self.assertIn("date_runtime.py", R.RUNTIME)
        self.assertIn("date_cfg.json", R.DATA)
        self.assertIn("date_cfg.json", R.SPLIT_CORE_DATA)
        self.assertIn("dateRules", candidate_entry.config_contract())

    def test_daily_profile_keeps_all_selected_tiers_and_does_not_force_one_date(self):
        import daily_runtime as DR
        saved = {"date": {"tiers": [dict(tier, times=5) for tier in date_tiers.load_tiers()[:2]],
                          "times": 5}}
        before = deepcopy(saved)
        _, profile = DR.simple_daily_profile(saved)
        self.assertEqual(profile["date"], saved["date"])
        self.assertEqual(saved, before)
        _, profile = DR.simple_daily_profile()
        self.assertEqual(profile["date"]["times"], 5)
        _, profile = DR.simple_daily_profile({"date": {"times": 2, "dry_run": True}})
        self.assertEqual(profile["date"], {"times": 2, "dry_run": True})

    def test_real_daily_flow_consumes_remaining_free_dates_after_activity_is_complete(self):
        import daily_runtime as DR
        import task_runner as TR
        from task_registry import TaskResult
        game = Game(4)
        snapshot = {qid: {"name": info[0], "finish": 2, "progress": []}
                    for qid, info in T.QUEST_ACT.items()}
        final = {"result": TaskResult(True, 0, "verified", idle=True),
                 "after": snapshot, "pending": [], "errors": []}
        with patch.object(T, "make_r", return_value=game), \
                patch.object(DR, "daily_snapshot", return_value=snapshot), \
                patch.object(DR, "finish_daily", return_value=final), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            result = DR.run_daily_flow(game.bot, params={"date": {"times": 5}}, keys=["date"],
                                       log=lambda _: None)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 4)
        self.assertEqual(game.info["plot_num"], 0)
        self.assertEqual(game.commands().count(11023), 4)
        self.assertEqual(result.replies[0]["verification"][0]["nodeDiamonds"], 800)


if __name__ == "__main__":
    unittest.main()
