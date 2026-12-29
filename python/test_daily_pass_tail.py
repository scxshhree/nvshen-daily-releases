"""Earned pass rewards on the actual daily tail; no network or real accounts."""

from copy import deepcopy
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import battlepass_runtime as BP
import daily_runtime as DR
import task_feature as T
import task_runner as TR
from task_registry import TaskResult
from test_daily_reward_tail import TailSession, idle_tail_result
from test_new_order_rewards import OrderGame
from test_battlepass_runtime import PassGame
import pass_unlock as U


class PassTailSession(TailSession):
    def __init__(self):
        super().__init__()
        self.order, self.passes = OrderGame(), PassGame()
        self.client.frames.extend(deepcopy(self.passes.cli.frames))
        self.order.cli = self.passes.cli = self.client

    def route(self, command, values):
        if command in (10500, 10501, 10502, 10503):
            return self.passes.send(command, values)
        if command in (28700, 28703, 28706, 28704):
            self.after_send(command)
            return self.order.send(command, values)
        if command in set(BP.QUERIES) | set(BP.CLAIMS):
            self.after_send(command)
            return self.passes.send(command, values)
        return super().route(command, values)


class DailyPassTailTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        replacement = patch.object(U, "RECEIPT_DIR", Path(temporary.name) / "receipts")
        replacement.start()
        self.addCleanup(replacement.stop)
        self.game, self.stopped, self.events = PassTailSession(), False, []
        ask = T._ask

        def immediate(*args, **kwargs):
            kwargs["quiet"] = 0
            return ask(*args, **kwargs)

        self.patches = [
            patch.object(T, "make_r", return_value=self.game.reader),
            patch.object(T, "_ask", side_effect=immediate),
            patch.object(TR.Runner, "ensure_alive", return_value=True)]
        for item in self.patches:
            item.start()
            self.addCleanup(item.stop)

    def run_daily(self, params=None, keys=None):
        return DR.run_daily_flow(
            self.game.bot, params=params or {}, stop=lambda: self.stopped,
            keys=list(DR.PASS_REWARD_KEYS) if keys is None else keys,
            on_progress=self.events.append, log=lambda _: None)

    def codes(self):
        return [code for code, _ in self.game.client.sent]

    def test_profiles_include_both_tails_without_broad_activity_or_long_modes(self):
        saved = {"battlepass": {"max_claim": 50}, "orderact": {"max_claim": 3}}
        before = deepcopy(saved)
        keys, params = DR.simple_daily_profile(saved)
        for key in DR.PASS_REWARD_KEYS:
            self.assertIn(key, DR.DAILY_FLOW)
            self.assertEqual(keys.count(key), 1)
            self.assertTrue(params[key]["claim"])
            self.assertFalse(params[key]["dry_run"])
        self.assertEqual(keys[-4:], ["orderact", "battlepass", "festival", "actclaim"])
        self.assertTrue(params["actclaim"]["pyramid_only"])
        self.assertEqual(params["actclaim"]["bids"], [993105])
        self.assertEqual(params["battlepass"]["max_claim"], 20)
        self.assertEqual(params["orderact"]["max_claim"], 3)
        self.assertFalse(set(keys) & {"labyrinth", "interstellar", "guildrace"})
        self.assertEqual(saved, before)

    def test_explicit_preview_claim_off_zero_and_submit_switch_are_preserved(self):
        original = {"orderact": {"dry_run": True, "max_claim": 0, "submit_tasks": False},
                    "battlepass": {"claim": False, "dry_run": True, "max_claim": 0}}
        _, params = DR.simple_daily_profile(original)
        for key in DR.PASS_REWARD_KEYS:
            for field, value in original[key].items():
                self.assertEqual(params[key][field], value)
        for option in ({"dry_run": True}, {"claim": False}, {"max_claim": 0}):
            self.game.client.sent.clear()
            result = self.run_daily({key: option for key in DR.PASS_REWARD_KEYS})
            self.assertTrue(result.ok, result.detail)
            self.assertFalse(set(self.codes()) & ({28704} | set(BP.CLAIMS)))
            self.assertEqual(DR.daily_outcome(result), "pending")
            self.assertEqual(len(DR.pending_daily_rewards(result.replies)), 2)

    def test_disabled_group_never_queries_either_pass_and_invalid_switch_fails_before_io(self):
        keys, _ = DR.simple_daily_profile({"actchain": {"claim_passes": False}})
        self.assertFalse(set(keys) & set(DR.PASS_REWARD_KEYS))
        result = self.run_daily({"actchain": {"claim_passes": False}})
        self.assertTrue(result.ok, result.detail)
        self.assertFalse(set(self.codes()) & ({28700, 28703, 28706} | set(BP.QUERIES)))
        self.game.client.sent.clear()
        for value in (None, 1, "true"):
            with self.assertRaises(ValueError):
                self.run_daily({"actchain": {"claim_passes": value}})
        self.assertEqual(self.codes(), [])

    def test_bad_profile_options_are_rejected_without_mutating_saved(self):
        for key in DR.PASS_REWARD_KEYS:
            for options in (None, [], {"max_claim": True}, {"max_claim": -1},
                            {"max_claim": 51}, {"dry_run": 1}, {"claim": "false"}):
                saved = {key: options}
                with self.assertRaises(ValueError):
                    DR.simple_daily_profile(saved)

    def test_native_claims_happen_after_independent_daily_finalization(self):
        result = self.run_daily()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 9)  # One daily, three order tiers, five pass claims.
        first = self.codes().index(28700)
        self.assertGreater(first, self.codes().index(10406))
        self.assertGreater(first, self.codes().index(20300))
        tails = [row for row in result.replies if row.get("phase") == "daily_rewards"]
        self.assertEqual([row["key"] for row in tails], list(DR.PASS_REWARD_KEYS))
        self.assertEqual([row["done"] for row in tails], [3, 5])
        self.assertTrue(all(row["remainingRewards"] == 0 for row in tails))
        self.assertEqual(DR.daily_outcome(result), "complete")
        self.assertTrue(all(row["confirmed"] for tail in tails for row in tail["verification"]
                            if row.get("cmd") in {28704} | set(BP.CLAIMS)))
        self.assertFalse(set(self.codes()) & {28701, 28705, 24951, 29332, 29621, 25230})
        self.game.client.close.assert_not_called()

    def test_duplicate_selection_and_rerun_never_repeat_claimed_tiers(self):
        result = self.run_daily(keys=["orderact", "orderact", "battlepass", "battlepass"])
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(len([row for row in result.replies if row.get("phase") == "daily_rewards"]), 2)
        self.game.client.sent.clear()
        again = self.run_daily()
        self.assertTrue(again.ok, again.detail)
        self.assertEqual(again.done, 0)
        self.assertFalse(set(self.codes()) & ({28704} | set(BP.CLAIMS)))

    def test_caps_preserve_done_but_report_remaining_reward_work_as_pending(self):
        result = self.run_daily({key: {"max_claim": 1} for key in DR.PASS_REWARD_KEYS})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        pending = DR.pending_daily_rewards(result.replies)
        self.assertEqual([(row["key"], row["remaining"]) for row in pending],
                         [("orderact", 2), ("battlepass", 4)])
        self.assertEqual(DR.daily_outcome(result), "pending")

    def test_unknown_ack_is_not_retried_or_hidden_by_other_tail_success(self):
        self.game.order.override = lambda cmd, values, reply: None if cmd == 28704 else reply
        result = self.run_daily()
        self.assertFalse(result.ok)
        self.assertEqual(self.codes().count(28704), 1)
        self.assertFalse(set(self.codes()) & set(BP.QUERIES))
        blocked = next(row for row in result.replies if row.get("key") == "battlepass")
        self.assertTrue(blocked["skipped"])
        self.assertEqual(blocked["verification"], [])
        self.assertEqual(DR.daily_outcome(result), "error")
        self.assertTrue(any("finalization" in row for row in result.replies))

    def test_failed_or_incomplete_daily_finalization_blocks_all_pass_io(self):
        for complete in (False, True):
            final = {"result": TaskResult(complete, 0, "Fixture"),
                     "after": {}, "pending": [], "errors": []}
            self.game.client.sent.clear()
            with patch.object(DR, "finish_daily", return_value=final):
                result = self.run_daily()
            self.assertFalse(result.ok)
            self.assertFalse(set(self.codes()) & ({28700, 28703, 28706} | set(BP.QUERIES)))

    def test_source_role_socket_day_transport_or_stop_after_finalization_blocks_tail(self):
        for kind in ("role", "socket", "day", "transport", "stop"):
            self.game, self.stopped = PassTailSession(), False
            with patch.object(T, "make_r", return_value=self.game.reader):
                finish = DR.finish_daily
                def change(*args, **kwargs):
                    value = finish(*args, **kwargs)
                    if kind == "role":
                        self.game.bot.role["rid"] += 1
                    elif kind == "socket":
                        self.game.client.sock = object()
                    elif kind == "day":
                        now = self.game.client.now()
                        self.game.client.now = lambda: now + 86400
                    elif kind == "transport":
                        self.game.client._transport_err = "fixture"
                    else:
                        self.stopped = True
                    return value
                with patch.object(DR, "finish_daily", side_effect=change):
                    result = self.run_daily()
            self.assertFalse(result.ok, (kind, result.detail))
            self.assertNotIn(28700, self.codes())
            self.assertNotIn(24952, self.codes())

    def test_missing_remaining_summary_is_not_full_tail_success(self):
        catalog = TR.build_tasks()
        catalog["orderact"].run = lambda *_: TaskResult(True, 0, "Fixture missing evidence", idle=True)
        with patch.object(TR, "build_tasks", return_value=catalog):
            result = self.run_daily(keys=["orderact"])
        self.assertFalse(result.ok)
        self.assertIn("剩余奖励统计", result.detail)


class DailyPassGuiTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def setUp(self):
        self._Base.setUp(self)
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        receipt_patch = patch.object(U, "RECEIPT_DIR", Path(temporary.name) / "receipts")
        receipt_patch.start()
        self.addCleanup(receipt_patch.stop)
        self.game = PassTailSession()
        self.bot = self.game.bot
        self.connect_fixture()
        self.fixture_patch = patch.object(T, "make_r", return_value=self.game.reader)
        self.fixture_patch.start()
        self.addCleanup(self.fixture_patch.stop)
        ask = T._ask

        def immediate(*args, **kwargs):
            kwargs["quiet"] = 0
            return ask(*args, **kwargs)

        self.ask_patch = patch.object(T, "_ask", side_effect=immediate)
        self.ask_patch.start()
        self.addCleanup(self.ask_patch.stop)

    def run_button(self, cap=None):
        catalog = TR.build_tasks()
        for key in DR.SIMPLE_DAILY_FLOW:
            if key not in DR.PASS_REWARD_KEYS:
                catalog[key].run = lambda *args, key=key: idle_tail_result(key)
        if cap is not None:
            for key in DR.PASS_REWARD_KEYS:
                self.window.params[key] = {"max_claim": cap}
        before = deepcopy(self.window.params), self.window.checked_keys()
        with patch.object(TR, "build_tasks", return_value=catalog):
            self.window.btn_daily.click()
            self.spin(lambda: not self.window._operation_active())
        self.assertEqual((self.window.params, self.window.checked_keys()), before)
        return self.window._last_daily_result

    def test_actual_main_daily_button_runs_both_registered_native_engines(self):
        result = self.run_button()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual([row["done"] for row in result.replies if row.get("key") in DR.PASS_REWARD_KEYS],
                         [3, 5])
        self.assertEqual(self.window.daily_progress.property("outcome"), "complete")
        self.assertTrue(self.window.btn_daily.isEnabled())
        self.assertFalse(self.window.worker.isRunning())
        self.game.client.close.assert_not_called()

    def test_capped_rewards_show_named_pending_even_with_all_four_chests(self):
        result = self.run_button(1)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.window.daily_progress.property("outcome"), "pending")
        self.assertIn("待办 2 项", self.window.lb_daily.text())
        states = {self.window.tb_stats.item(row, 0).text(): self.window.tb_stats.item(row, 1).text()
                  for row in range(self.window.tb_stats.rowCount())}
        self.assertIn("待领2项", states["英靈戰令"])
        self.assertIn("待领4项", states["模因戰令"])

    def test_daily_panel_contains_both_frontend_named_cards(self):
        import panel_daily_dungeon as P
        with patch.object(P.DailyDungeonPanel, "_load_accounts"):
            panel = P.DailyDungeonPanel(bot_getter=lambda: self.bot)
        self.addCleanup(panel.deleteLater)
        self.assertEqual(panel._cards["orderact"].spec["name"], "英靈戰令")
        self.assertEqual(panel._cards["battlepass"].spec["name"], "模因戰令")
        panel._last_daily_result = TaskResult(True, 0, replies=[
            {"finalization": {"chests": list(DR.TIERS)}},
            {"key": "orderact", "name": "英靈戰令", "phase": "daily_rewards", "remainingRewards": 1}])
        panel._stop = False
        panel._on_short_daily_done(True, 0)
        self.assertIn("战令奖励仍有待办", panel.lb_state.text())


if __name__ == "__main__":
    unittest.main()
