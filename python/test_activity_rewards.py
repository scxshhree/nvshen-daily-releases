"""Dedicated activity paths; synthetic server replies, no saved-account access."""

import ast
import copy
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import mock_open, patch

import activity_rewards as AR
import modes_new as MN
import task_runner as TR
from nvshen_bot import Codec


class FakeBot:
    def __init__(self, replies):
        self.replies = {key: iter(values) for key, values in replies.items()}
        self.calls = []
        self.log = lambda text: None
        self.pending = []
        self.cli = SimpleNamespace(
            now=lambda: 100, sock=object(), frames=[],
            codec=Codec(json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))),
            send=self.send, pump=self.pump)

    def send(self, command, values):
        self.pending = self.ask(command, values)

    def pump(self, **options):
        pending, self.pending = self.pending, []
        self.cli.frames.extend(pending)
        return pending

    def ask(self, cmd, values, **kwargs):
        self.calls.append((cmd, dict(values)))
        key = (cmd, values["group_id"]) if "group_id" in values else cmd
        data = next(self.replies[key])
        if isinstance(data, Exception):
            raise data
        return [] if data is None else [(cmd, copy.deepcopy(data))]


def catalog(*events):
    return {"holiday_list": list(events)}


def theme(gid=3):
    return {"bid": 997013 if gid == 3 else 997018,
            "cli_type": 630 if gid == 3 else 634}


def award(state=1, star=5):
    return {"star": star, "free_state": state, "free_itemid": 10, "free_num": 1}


def classic(bid=100, locked=1, state=1, expiry=200):
    return {"end_time": expiry, "choose_partner_bid": bid, "choose_partner_star": 5,
            "islock": locked, "award_list": [award(state)]}


def context(key="starup", **params):
    return {"params": {key: dict({"do": True, "dry_run": False}, **params)}}


def monday(states=(1, 0, 0), expiry=200):
    return {"end_time": expiry, "reward_list": [
        {"state": state, "item_list": [{"item_id": index + 1, "item_num": 1}]}
        for index, state in enumerate(states)]}


class ActivityRewardTests(unittest.TestCase):
    def test_reward_assets_present_in_each_build_manifest(self):
        root = Path(__file__).parent
        assets = {"ts_groups.json", "endless_first.json", "drama_reward_cfg.json",
                  "activity_reward_cfg.json", "src_lua/config/formation_data.lua",
                  "src_lua/config/combat_type_data.lua"}
        for name, fields in (("build_exe.py", ("DEV_DATAS", "RELEASE_DATA_FILES")),
                             ("build_release.py", ("DATA", "SPLIT_CORE_DATA"))):
            tree = ast.parse((root / name).read_text(encoding="utf-8-sig"))
            lists = {node.targets[0].id: ast.literal_eval(node.value)
                     for node in tree.body
                     if isinstance(node, ast.Assign) and len(node.targets) == 1
                     and isinstance(node.targets[0], ast.Name)
                     and node.targets[0].id in fields}
            for field in fields:
                values = {row[0] if isinstance(row, tuple) else row for row in lists[field]}
                self.assertTrue(assets <= values, (name, field))

    def test_frozen_runtime_reads_theme_config_from_resource_directory(self):
        with tempfile.TemporaryDirectory() as folder:
            config = [{"function_id": 630, "group_id": 3, "holiday_id": 997013}]
            (Path(folder) / "ts_groups.json").write_text(json.dumps(config), encoding="utf-8")
            script = (
                "import sys; sys.frozen=True; sys._MEIPASS=sys.argv[1]; "
                "import activity_rewards as a; "
                "print(a.resolve_theme_groups({997013:{'bid':997013,'cli_type':630}})[0]['group_id'])"
            )
            result = subprocess.run(
                [sys.executable, "-X", "utf8", "-c", script, folder],
                cwd=str(Path(__file__).parent), capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), "3")

    def test_invalid_reward_preview_is_rejected_before_account_lookup(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("reward_preview_audit", path)
        audit = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(audit)
        for tasks, execute, finalize in (("arena", False, False),
                                          ("starup", True, False),
                                          ("starup", False, True),
                                          ("", False, False)):
            args = SimpleNamespace(
                tasks=tasks, execute=execute, finalize=finalize, preview_rewards=True,
                inspect="", legacy_requests=False)
            with self.subTest(tasks=tasks, execute=execute, finalize=finalize), \
                    patch.object(audit, "saved_account") as saved:
                with self.assertRaisesRegex(RuntimeError, "奖励预览"):
                    audit.run(args)
                saved.assert_not_called()

    def test_ts_registered_entry_fetches_actual_group_state(self):
        bot = FakeBot({
            16601: [catalog(theme())],
            (30400, 3): [{"end_time": 200}],
            (30401, 3): [{"partner_star": 5, "award_list": []}],
            (30416, 3): [{"gift_list": []}],
        })
        with patch.object(TR, "state", return_value={"end_time": 200}):
            result = TR.build_tasks()["ts"].run(bot, {})
        self.assertTrue(result.ok)
        self.assertIn((30401, {"group_id": 3}), bot.calls)

    def test_ts_inactive_group_sends_no_detail_or_claim(self):
        bot = FakeBot({16601: [catalog(theme())], (30400, 3): [{"end_time": 0}]})
        result = AR.run_themes(bot, {})
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual([cmd for cmd, _ in bot.calls], [16601, 30400])

    def test_ts_catalog_without_themes_never_guesses_groups(self):
        bot = FakeBot({16601: [catalog({"bid": 1, "cli_type": 15})]})
        result = AR.run_themes(bot, {})
        self.assertTrue(result.ok)
        self.assertEqual(bot.calls, [(16601, {})])

    def test_ts_wrong_activity_identity_never_queries_group(self):
        bot = FakeBot({16601: [catalog({"bid": 1, "cli_type": 630})]})
        result = AR.run_themes(bot, {})
        self.assertFalse(result.ok)
        self.assertEqual(bot.calls, [(16601, {})])

    def test_ts_corrupt_group_config_never_guesses(self):
        bot = FakeBot({16601: [catalog(theme())]})
        with patch("builtins.open", mock_open(read_data="{}")):
            result = AR.run_themes(bot, {})
        self.assertFalse(result.ok)
        self.assertEqual(bot.calls, [(16601, {})])

    def test_ts_free_star_requires_state_and_period_recheck(self):
        bot = FakeBot({
            16601: [catalog(theme())],
            (30400, 3): [{"end_time": 200}, {"end_time": 200}],
            (30401, 3): [{"partner_star": 5, "award_list": [award()]},
                         {"partner_star": 5, "award_list": [award(2)]}],
            (30402, 3): [{"code": 1}], (30416, 3): [{"gift_list": []}],
        })
        result = AR.run_themes(bot, {})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual([cmd for cmd, _ in bot.calls],
                         [16601, 30400, 30401, 30402, 30401, 30400, 30416])

    def test_ts_changed_period_does_not_count_old_ack(self):
        bot = FakeBot({
            16601: [catalog(theme())],
            (30400, 3): [{"end_time": 200}, {"end_time": 300}],
            (30401, 3): [{"partner_star": 5, "award_list": [award()]},
                         {"partner_star": 5, "award_list": [award(2)]}],
            (30402, 3): [{"code": 1}],
        })
        result = AR.run_themes(bot, {})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertNotIn(30416, [cmd for cmd, _ in bot.calls])

    def test_ts_unknown_group_reply_stops_before_other_uncorrelated_group(self):
        bot = FakeBot({16601: [catalog(theme(), theme(7))],
                       (30400, 3): [None]})
        result = AR.run_themes(bot, {})
        self.assertFalse(result.ok)
        self.assertEqual(bot.calls[-1], (30400, {"group_id": 3}))
        self.assertFalse(any(values.get("group_id") == 7 for _, values in bot.calls))

    def test_ts_unknown_claim_does_not_replay_or_start_another_group(self):
        bot = FakeBot({
            16601: [catalog(theme(), theme(7))],
            (30400, 3): [{"end_time": 200}],
            (30401, 3): [{"partner_star": 5, "award_list": [award()]}],
            (30402, 3): [None],
        })
        result = AR.run_themes(bot, {})
        self.assertFalse(result.ok)
        self.assertEqual([cmd for cmd, _ in bot.calls],
                         [16601, 30400, 30401, 30402])

    def test_ts_only_zero_price_gift_is_claimed_and_rechecked(self):
        free = {"id": 1, "price": 0, "cnt": 0, "limit": 1}
        paid = {"id": 2, "price": 99, "cnt": 0, "limit": 1}
        bot = FakeBot({
            16601: [catalog(theme())],
            (30400, 3): [{"end_time": 200}, {"end_time": 200}],
            (30401, 3): [{"partner_star": 0, "award_list": []}],
            (30416, 3): [{"gift_list": [free, paid]},
                         {"gift_list": [dict(free, cnt=1), paid]}],
            (30417, 3): [{"code": 1}],
        })
        result = AR.run_themes(bot, {})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(bot.calls[4], (30417, {"group_id": 3}))

    def test_ts_paid_only_or_used_gift_never_sends_claim(self):
        for gift in ({"id": 1, "price": 99, "cnt": 0, "limit": 1},
                     {"id": 1, "price": 0, "cnt": 1, "limit": 1}):
            with self.subTest(gift=gift):
                bot = FakeBot({
                    16601: [catalog(theme())], (30400, 3): [{"end_time": 200}],
                    (30401, 3): [{"partner_star": 0, "award_list": []}],
                    (30416, 3): [{"gift_list": [gift]}],
                })
                result = AR.run_themes(bot, {})
                self.assertTrue(result.ok)
                self.assertTrue(result.idle)
                self.assertNotIn(30417, [cmd for cmd, _ in bot.calls])

    def test_ts_zero_id_free_gift_is_valid_and_independently_confirmed(self):
        free = {"id": 0, "price": 0, "cnt": 0, "limit": 1}
        bot = FakeBot({
            16601: [catalog(theme())],
            (30400, 3): [{"end_time": 200}, {"end_time": 200}],
            (30401, 3): [{"partner_star": 0, "award_list": []}],
            (30416, 3): [{"gift_list": [free]}, {"gift_list": [dict(free, cnt=1)]}],
            (30417, 3): [{"code": 1}],
        })
        result = AR.run_themes(bot, {})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)

    def test_ts_zero_id_nonfree_gift_is_invalid(self):
        with self.assertRaises(ValueError):
            AR._gifts({"gift_list": [{"id": 0, "price": 1, "cnt": 0, "limit": 1}]})

    def test_new_theme_mapping_matches_exported_latest_group(self):
        selected = AR.resolve_theme_groups({
            997023: {"bid": 997023, "cli_type": 638}})
        self.assertEqual([row["group_id"] for row in selected], [11])

    def test_ts_missing_gift_price_is_failure_not_free_default(self):
        bot = FakeBot({
            16601: [catalog(theme())], (30400, 3): [{"end_time": 200}],
            (30401, 3): [{"partner_star": 0, "award_list": []}],
            (30416, 3): [{"gift_list": [{"id": 1, "cnt": 0, "limit": 1}]}],
        })
        result = AR.run_themes(bot, {})
        self.assertFalse(result.ok)
        self.assertNotIn(30417, [cmd for cmd, _ in bot.calls])

    def test_ts_dry_run_does_not_send_star_or_gift_claim(self):
        bot = FakeBot({
            16601: [catalog(theme())], (30400, 3): [{"end_time": 200}],
            (30401, 3): [{"partner_star": 5, "award_list": [award()]}],
            (30416, 3): [{"gift_list": [{"id": 1, "price": 0, "cnt": 0, "limit": 1}]}],
        })
        result = AR.run_themes(bot, context("ts", dry_run=True))
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual(result.done, 0)
        self.assertEqual([cmd for cmd, _ in bot.calls], [16601, 30400, 30401, 30416])

    def test_starup_registered_entry_does_not_claim_locked_state_zero(self):
        bot = FakeBot({29200: [classic(state=0)]})
        result = TR.build_tasks()["starup"].run(bot, context())
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(bot.calls, [(29200, {})])

    def test_starup_ready_state_one_has_independent_recheck(self):
        bot = FakeBot({29200: [classic(), classic(state=2)], 29204: [{"code": 1}]})
        result = AR.run_starup(bot, context())
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual([cmd for cmd, _ in bot.calls], [29200, 29204, 29200])

    def test_starup_select_lock_and_reward_are_independently_verified(self):
        selected, locked = classic(locked=0), classic()
        bot = FakeBot({
            29200: [classic(bid=0, locked=0, state=0), selected, locked, classic(state=2)],
            29201: [{"code": 1, "partner_list": [
                {"partner_id": 10, "partner_baseid": 999},
                {"partner_id": 20, "partner_baseid": 100}]}],
            29202: [{"code": 1}], 29203: [{"code": 1}], 29204: [{"code": 1}],
        })
        result = AR.run_starup(bot, context(partner_id=20))
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertIn((29202, {"partner_id": 20}), bot.calls)
        self.assertEqual(sum(row["kind"] == "setup" and row["confirmed"]
                             for row in result.replies), 2)
        self.assertEqual([cmd for cmd, _ in bot.calls],
                         [29200, 29201, 29202, 29200, 29203, 29200, 29204, 29200])

    def test_starup_missing_ack_does_not_lock_or_claim(self):
        bot = FakeBot({
            29200: [classic(bid=0, locked=0, state=0)],
            29201: [{"code": 1, "partner_list": [
                {"partner_id": 20, "partner_baseid": 100}]}],
            29202: [None],
        })
        result = AR.run_starup(bot, context())
        self.assertFalse(result.ok)
        self.assertEqual([cmd for cmd, _ in bot.calls], [29200, 29201, 29202])

    def test_starup_cancel_after_select_never_locks_or_counts_reward(self):
        bot = FakeBot({
            29200: [classic(bid=0, locked=0, state=0)],
            29201: [{"code": 1, "partner_list": [
                {"partner_id": 20, "partner_baseid": 100}]}],
            29202: [{"code": 1}],
        })
        ctx = context()
        ctx["stop"] = lambda: any(cmd == 29202 for cmd, _ in bot.calls)
        result = AR.run_starup(bot, ctx)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertNotIn(29203, [cmd for cmd, _ in bot.calls])

    def test_starup_dry_selection_never_locks_or_claims(self):
        bot = FakeBot({
            29200: [classic(bid=0, locked=0, state=0)],
            29201: [{"code": 1, "partner_list": [
                {"partner_id": 20, "partner_baseid": 100}]}],
        })
        result = AR.run_starup(bot, context(dry_run=True))
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual([cmd for cmd, _ in bot.calls], [29200, 29201])

    def test_starup_unknown_configured_partner_never_falls_back(self):
        bot = FakeBot({
            29200: [classic(bid=0, locked=0, state=0)],
            29201: [{"code": 1, "partner_list": [
                {"partner_id": 20, "partner_baseid": 100}]}],
        })
        result = AR.run_starup(bot, context(partner_id=99))
        self.assertFalse(result.ok)
        self.assertEqual([cmd for cmd, _ in bot.calls], [29200, 29201])

    def test_starup_wrong_selected_identity_never_locks_or_claims(self):
        bot = FakeBot({
            29200: [classic(bid=0, locked=0, state=0), classic(bid=999, locked=0)],
            29201: [{"code": 1, "partner_list": [
                {"partner_id": 20, "partner_baseid": 100}]}],
            29202: [{"code": 1}],
        })
        result = AR.run_starup(bot, context())
        self.assertFalse(result.ok)
        self.assertNotIn(29203, [cmd for cmd, _ in bot.calls])

    def test_starup_rejected_lock_stops_before_reward(self):
        bot = FakeBot({29200: [classic(locked=0)], 29203: [{"code": 0}]})
        result = AR.run_starup(bot, context())
        self.assertFalse(result.ok)
        self.assertEqual([cmd for cmd, _ in bot.calls], [29200, 29203])

    def test_starup_claim_only_never_selects_or_locks(self):
        for initial in (classic(bid=0, locked=0), classic(locked=0)):
            with self.subTest(initial=initial):
                bot = FakeBot({29200: [initial]})
                result = AR.run_starup(bot, context(), setup=False)
                self.assertTrue(result.skipped)
                self.assertEqual(bot.calls, [(29200, {})])

    def test_starup_missing_reply_is_not_closed_activity(self):
        result = AR.run_starup(FakeBot({29200: [None]}), context())
        self.assertFalse(result.ok)
        self.assertFalse(result.idle)

    def test_starup_unchanged_or_new_period_is_not_confirmed(self):
        for after in (classic(), classic(state=2, expiry=300)):
            with self.subTest(after=after):
                bot = FakeBot({29200: [classic(), after], 29204: [{"code": 1}]})
                result = AR.run_starup(bot, context())
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(sum(cmd == 29204 for cmd, _ in bot.calls), 1)

    def test_starup_partial_confirmed_count_survives_send_exception(self):
        before, after = classic(), classic(state=2)
        before["award_list"].append(award(star=6))
        after["award_list"].append(award(star=6))
        bot = FakeBot({29200: [before, after], 29204: [{"code": 1}, OSError("send")]})
        result = AR.run_starup(bot, context())
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)

    def test_starup_dry_or_disabled_does_not_mutate(self):
        for params in (context(dry_run=True), context(do=False)):
            with self.subTest(params=params):
                bot = FakeBot({29200: [classic()]})
                result = AR.run_starup(bot, params)
                self.assertTrue(result.skipped)
                self.assertEqual(bot.calls, [(29200, {})])

    def test_stop_before_any_query(self):
        for run in (AR.run_starup, AR.run_themes, AR.run_fixed_starup, AR.run_monday_gifts):
            with self.subTest(run=run.__name__):
                bot = FakeBot({})
                result = run(bot, {"stop": lambda: True})
                self.assertFalse(result.ok)
                self.assertEqual(bot.calls, [])

    def test_fixed_starup_uses_its_distinct_state_and_claim(self):
        initial = {"end_time": 200, "partner_bid": 100, "award_list": [award()]}
        after = dict(initial, award_list=[award(2)])
        bot = FakeBot({29211: [initial, after], 29212: [{"code": 1}]})
        result = AR.run_fixed_starup(bot, context())
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual([cmd for cmd, _ in bot.calls], [29211, 29212, 29211])

    def test_generic_activity_routes_classic_by_panel_not_cli_type_name(self):
        events = catalog({"bid": 991057, "panel_type": 155, "cli_type": 542})
        summary = catalog({"bid": 991057, "can_get_num": 1})
        bot = FakeBot({29200: [classic(), classic(state=2)], 29204: [{"code": 1}]})
        with patch.object(TR, "state", side_effect=[events, summary]), \
                patch.object(TR, "probe_cmd") as probe:
            result = TR._mk_actclaim().run(bot, {})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        probe.assert_not_called()
        self.assertEqual([cmd for cmd, _ in bot.calls], [29200, 29204, 29200])

    def test_generic_activity_same_cli_type_on_common_panel_still_queries_detail(self):
        events = catalog({"bid": 993014, "panel_type": 16, "cli_type": 542,
                          "cli_type_name": "zhutishengxing"})
        summary = catalog({"bid": 993014, "can_get_num": 0})
        detail = {"bid": 993014, "finish": 0, "aim_list": []}
        with patch.object(TR, "state", side_effect=[events, summary]), \
                patch.object(TR, "probe_cmd", return_value=[(16603, detail)]) as probe:
            result = TR._mk_actclaim().run(FakeBot({}), {})
        self.assertTrue(result.ok)
        probe.assert_called_once()

    def test_generic_activity_runs_multiple_theme_panels_only_once(self):
        events = catalog(theme(), theme(7))
        summary = catalog()
        with patch.object(TR, "state", side_effect=[events, summary]), \
                patch.object(TR, "probe_cmd") as probe, \
                patch.object(AR, "run_themes", return_value=MN.TaskResult(True)) as run:
            result = TR._mk_actclaim().run(FakeBot({}), {})
        self.assertTrue(result.ok)
        run.assert_called_once()
        probe.assert_not_called()

    def test_generic_activity_respects_child_preview_without_blocking_other_rewards(self):
        events = catalog(theme(), {"bid": 991057, "panel_type": 155, "cli_type": 542})
        gift = {"id": 1, "price": 0, "cnt": 0, "limit": 1}
        for parent_preview, theme_preview, classic_preview, other_calls in (
                (False, True, False, [29200, 29204, 29200]),
                (True, False, False, [29200]),
                (False, True, True, [29200])):
            with self.subTest(parent=parent_preview, theme=theme_preview, classic=classic_preview):
                bot = FakeBot({
                    (30400, 3): [{"end_time": 200}],
                    (30401, 3): [{"partner_star": 5, "award_list": [award()]}],
                    (30416, 3): [{"gift_list": [gift]}],
                    29200: [classic(), classic(state=2)],
                    29204: [{"code": 1}],
                })
                params = {"actclaim": {"dry_run": parent_preview},
                          "ts": {"dry_run": theme_preview},
                          "starup": {"dry_run": classic_preview}}
                with patch.object(TR, "state", side_effect=[events, catalog()]):
                    result = TR._mk_actclaim().run(bot, {"params": params, "log": bot.log})
                self.assertTrue(result.ok, result.detail)
                self.assertEqual(result.done, 0 if parent_preview or classic_preview else 1)
                self.assertEqual(result.skipped, parent_preview)
                self.assertEqual([cmd for cmd, _ in bot.calls],
                                 [30400, 30401, 30416] + other_calls)
                self.assertEqual(params["ts"]["dry_run"], theme_preview)
                self.assertEqual(params["starup"]["dry_run"], classic_preview)

    def test_monday_claim_requires_independent_matching_stage(self):
        bot = FakeBot({30116: [monday(), monday((2, 0, 0))], 30117: [{"code": 1}]})
        result = AR.run_monday_gifts(bot, {})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual([cmd for cmd, _ in bot.calls], [30116, 30117, 30116])

    def test_monday_claims_newly_ready_stages_only_after_rechecking(self):
        bot = FakeBot({
            30116: [monday(), monday((2, 1, 0)), monday((2, 2, 0))],
            30117: [{"code": 1}, {"code": 1}],
        })
        result = AR.run_monday_gifts(bot, {})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 2)

    def test_monday_unknown_ack_never_replays(self):
        bot = FakeBot({30116: [monday()], 30117: [None]})
        result = AR.run_monday_gifts(bot, {})
        self.assertFalse(result.ok)
        self.assertEqual(bot.calls, [(30116, {}), (30117, {})])

    def test_monday_unchanged_or_changed_reward_cannot_confirm(self):
        changed = monday((2, 0, 0))
        changed["reward_list"][0]["item_list"][0]["item_id"] = 99
        for after in (monday(), changed):
            with self.subTest(after=after):
                bot = FakeBot({30116: [monday(), after], 30117: [{"code": 1}]})
                result = AR.run_monday_gifts(bot, {})
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)

    def test_monday_unready_or_already_claimed_does_not_send_claim(self):
        for initial in (monday((0, 0, 0), expiry=0), monday((2, 2, 2))):
            with self.subTest(initial=initial):
                bot = FakeBot({30116: [initial]})
                result = AR.run_monday_gifts(bot, {})
                self.assertTrue(result.ok)
                self.assertTrue(result.idle)
                self.assertEqual(bot.calls, [(30116, {})])

    def test_monday_remaining_seconds_is_not_an_absolute_epoch(self):
        bot = FakeBot({30116: [monday(expiry=56194), monday((2, 0, 0), expiry=56193)],
                       30117: [{"code": 1}]})
        bot.cli.now = lambda: 1792970_000
        result = AR.run_monday_gifts(bot, {})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)

    def test_monday_dry_run_only_queries(self):
        bot = FakeBot({30116: [monday()]})
        result = AR.run_monday_gifts(bot, context("actclaim", dry_run=True))
        self.assertTrue(result.skipped)
        self.assertEqual(bot.calls, [(30116, {})])

    def test_monday_missing_or_invalid_state_is_failure(self):
        for initial in (None, {}, {"end_time": 200, "reward_list": []}):
            with self.subTest(initial=initial):
                result = AR.run_monday_gifts(FakeBot({30116: [initial]}), {})
                self.assertFalse(result.ok)
                self.assertFalse(result.idle)

    def test_generic_activity_routes_monday_without_generic_probe(self):
        events = catalog({"bid": 993107, "cli_type": 621})
        summary = catalog({"bid": 993107, "can_get_num": 1})
        bot = FakeBot({30116: [monday(), monday((2, 0, 0))], 30117: [{"code": 1}]})
        from test_shop_queries import shop_fixture
        icons = shop_fixture(bot.cli.codec.recv["10924"])
        field = next(row for row in bot.cli.codec.recv["10924"] if row["name"] == "act_list")
        icon = shop_fixture(field["fields"])
        icon.update(id=621, status=1)
        icons["act_list"] = [icon]
        bot.replies[10924] = iter([icons])
        with patch.object(TR, "state", side_effect=[events, summary]), \
                patch.object(TR, "probe_cmd") as probe:
            result = TR._mk_actclaim().run(bot, {})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        probe.assert_not_called()


if __name__ == "__main__":
    unittest.main()
