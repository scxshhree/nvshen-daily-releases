"""Completed dispatch rewards survive a finished daily objective without new orders."""

from copy import deepcopy
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import daily_runtime as DR
import dispatch_run as D
import guildbox_runtime as G
import task_config as TC
import task_feature as TF
import task_runner as TR
import test_daily_dispatch_budget as BudgetTests
from test_daily_dispatch_budget import DailyDispatchSession
from test_guildbox_runtime import RewardSession, order, orders


class ClaimGame(RewardSession):
    def __init__(self):
        super().__init__()
        self.voyage = orders(order(1), order(2), order(3, status=2), order(4, status=1))
        self.on_send = lambda command: None
        self.after_send = lambda command: None
        self.seed_frames()

    def seed_frames(self):
        self.cli.frames = [(23800, deepcopy(self.voyage))]

    def send(self, command, values=None, **options):
        self.on_send(command)
        value = super().send(command, values, **options)
        self.after_send(command)
        return value


class DispatchClaimTests(unittest.TestCase):
    def run_task(self, game, options=None, stop=None):
        params = {"claim_only": True, "max_orders": 0}
        params.update(options or {})
        with patch.object(TF, "make_r", return_value=game), \
                patch("daily_fixes.claim_idle") as idle, patch.object(D, "dispatch_run") as planner:
            result = TR.build_tasks()["dispatch"].run(game.bot, {
                "params": {"dispatch": params}, "stop": stop, "log": lambda _: None})
        idle.assert_not_called()
        planner.assert_not_called()
        return result

    def test_only_ready_orders_claimed_once_and_other_orders_and_counters_preserved(self):
        game = ClaimGame()
        before = deepcopy(game.voyage)
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(game.commands(), [23800, 23806, 23800])
        self.assertEqual(result.replies[0]["claimedOrders"], [1, 2])
        self.assertEqual(result.replies[0]["lastState"], G.dispatch_claim_expected(
            G.dispatch_claim_state(game.cli.codec, before), [1, 2]))
        self.assertTrue(result.replies[2]["confirmed"])
        self.assertTrue(self.run_task(game).idle)
        self.assertEqual(game.commands().count(23806), 1)

    def test_actual_two_channel_claims_codec_roundtrip_and_same_engine_replay(self):
        for channel in ("h365", "main14"):
            receipt = json.loads((Path(__file__).resolve().parents[1] /
                                 ("reports/python-dispatch-claims-" + channel + "-20261028.json")
                                 ).read_text(encoding="utf-8"))
            self.assertTrue(receipt["passed"])
            self.assertTrue(receipt["independentStateVerified"])
            records = receipt["phases"][0]["verification"]
            game = ClaimGame()
            game.voyage = deepcopy(next(row["reply"] for row in records if row.get("cmd") == 23800))
            result = self.run_task(game)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, 2)
            self.assertEqual(result.replies[0]["lastState"],
                             G.dispatch_claim_state(game.cli.codec, receipt["statesAfter"]["dispatch"]))
            for row in records:
                if row.get("cmd"):
                    body = game.cli.codec.enc_fields(game.cli.codec.recv[str(row["cmd"])], row["reply"])
                    self.assertEqual(game.cli.codec.decode(row["cmd"], body), row["reply"])

    def test_unfinished_order_does_not_become_ready_just_because_end_time_passed(self):
        game = ClaimGame()
        game.voyage = orders(order(1, status=2, end_time=1))
        result = self.run_task(game)
        self.assertTrue(result.idle)
        self.assertEqual(game.commands(), [23800])

    def test_acknowledged_expired_status2_order_requires_exact_removal(self):
        game = ClaimGame()
        game.cli.now = lambda: 1000
        game.voyage["order_list"][2]["end_time"] = 999
        before = deepcopy(game.voyage)
        after = deepcopy(before)
        after["order_list"] = after["order_list"][3:]
        game.overrides[23806] = {"flag": 1, "msg": "", "order_list": [
            {"order_id": 1}, {"order_id": 2}, {"order_id": 3}]}
        game.overrides[23800] = [before, after]
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual(game.commands().count(23806), 1)

    def test_future_status2_order_cannot_be_confirmed_by_ack(self):
        game = ClaimGame()
        game.cli.now = lambda: 1000
        game.voyage["order_list"][2]["end_time"] = 1001
        game.overrides[23806] = {"flag": 1, "msg": "", "order_list": [
            {"order_id": 1}, {"order_id": 2}, {"order_id": 3}]}
        self.assertFalse(self.run_task(game).ok)
        self.assertEqual(game.commands(), [23800, 23806])

    def test_preview_only_queries_and_explicit_zero_send_budget_is_unchanged_without_mode(self):
        game = ClaimGame()
        result = self.run_task(game, {"dry_run": True})
        self.assertTrue(result.skipped)
        self.assertEqual(result.done, 0)
        self.assertEqual(result.replies[0]["readyOrders"], 2)
        self.assertEqual(game.commands(), [23800])
        game = ClaimGame()
        with patch.object(TF, "make_r", return_value=game):
            result = D._mk_dispatch2().run(game.bot, {"params": {"dispatch": {"max_orders": 0}}})
        self.assertTrue(result.ok)
        self.assertEqual(game.calls, [])

    def test_invalid_claim_mode_and_preview_options_fail_before_packets(self):
        for options in ({"claim_only": 1}, {"dry_run": "false"}, {"max_orders": True}):
            game = ClaimGame()
            with patch.object(TF, "make_r", return_value=game):
                result = D._mk_dispatch2().run(game.bot, {"params": {"dispatch": options}})
            self.assertFalse(result.ok)
            self.assertEqual(game.calls, [])

    def test_missing_partial_extended_duplicate_or_invalid_state_never_claims(self):
        for reply in (None, {}, orders(order(status=True)), orders(order(), order()),
                      dict(orders(), _trailing=0), {"order_list": []}):
            game = ClaimGame()
            game.overrides[23800] = reply
            self.assertFalse(self.run_task(game).ok, reply)
            self.assertNotIn(23806, game.commands())

    def test_unknown_wrong_or_refused_ack_is_retained_and_never_replayed(self):
        for reply in (None, {}, {"flag": True, "msg": "", "order_list": []},
                      {"flag": 0, "msg": "", "order_list": []},
                      {"flag": 1, "order_list": [{"order_id": 1}]},
                      {"flag": 1, "msg": "", "order_list": [{"order_id": 3}]},
                      {"flag": 1, "msg": "", "order_list": [{"order_id": 1}] * 2}):
            game = ClaimGame()
            game.overrides[23806] = reply
            result = self.run_task(game)
            self.assertFalse(result.ok, reply)
            self.assertEqual(result.done, 0)
            self.assertEqual(game.commands().count(23806), 1)
            self.assertEqual(result.replies[-1]["cmd"], 23806)

    def test_ack_only_and_unrelated_order_or_refresh_changes_are_not_confirmation(self):
        for fault in ("ack-only", "drop-other", "change-other", "free-counter", "paid-counter"):
            game = ClaimGame()
            if fault == "ack-only":
                game.confirm_voyage = False
            else:
                def mutate(command):
                    if command != 23806:
                        return
                    if fault == "drop-other":
                        game.voyage["order_list"].pop()
                    elif fault == "change-other":
                        game.voyage["order_list"][0]["status"] = 3
                    else:
                        game.voyage["free_times" if fault == "free-counter" else "coin_times"] += 1
                game.after_send = mutate
            result = self.run_task(game)
            self.assertFalse(result.ok, fault)
            self.assertEqual(result.done, 0)
            self.assertEqual(game.commands().count(23806), 1)

    def test_partial_exact_claim_is_retained_without_second_batch_or_retry(self):
        game = ClaimGame()
        game.overrides[23806] = {"flag": 1, "msg": "", "order_list": [{"order_id": 1}]}
        after = deepcopy(game.voyage)
        after["order_list"].pop(0)
        game.overrides[23800] = [deepcopy(game.voyage), after]
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["claimedOrders"], [1])
        self.assertEqual(game.commands().count(23806), 1)

    def test_stop_role_socket_bot_reader_transport_change_blocks_followups(self):
        for fault in ("stop", "role", "socket", "bot", "reader", "transport"):
            game = ClaimGame()
            stopped = [False]
            def mutate(command):
                if command != 23806:
                    return
                if fault == "stop":
                    stopped[0] = True
                elif fault == "role":
                    game.bot.role["rid"] += 1
                elif fault == "socket":
                    game.cli.sock = object()
                elif fault == "bot":
                    game.bot.cli = object()
                elif fault == "reader":
                    game.cli = object()
                else:
                    game.cli._transport_err = "fixture"
            game.after_send = mutate
            result = self.run_task(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok, fault)
            self.assertEqual(game.commands(), [23800, 23806])
        game = ClaimGame()
        self.assertFalse(self.run_task(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])

    def test_cross_day_or_send_exception_preserves_unknown_attempt_without_replay(self):
        game = ClaimGame()
        now = [datetime(2026, 10, 28, 23, 59, 59, tzinfo=timezone(timedelta(hours=8)))]
        game.after_send = lambda command: now.__setitem__(
            0, now[0] + timedelta(seconds=2)) if command == 23806 else None
        with patch("datetime.datetime", SimpleNamespace(now=lambda tz: now[0])):
            self.assertFalse(self.run_task(game).ok)
        self.assertEqual(game.commands(), [23800, 23806])
        game = ClaimGame()
        game.overrides[23806] = OSError("fixture")
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertIsNone(result.replies[-1]["reply"])
        self.assertEqual(game.commands().count(23806), 1)

    def test_single_reply_query_stops_on_own_reply_not_a_different_push(self):
        class Client:
            def send(self, *args):
                pass
            def pump(self, **options):
                self.options = options
                return [(23800, orders())]
        client = Client()
        TF._ask(client, 23806)
        self.assertTrue(client.options["until"](23806))
        self.assertFalse(client.options["until"](23800))
        self.assertNotIn(23800, TF._SINGLE_REPLY_COMMANDS)
        self.assertFalse(TC.defaults("dispatch")["claim_only"])


class DailyClaimSession(DailyDispatchSession):
    def __init__(self):
        super().__init__(3)
        self.orders = [order(1), order(2), order(3, status=2)]

    def send(self, command, values=None, **options):
        if command == 23806:
            self.calls.append((command, {}))
            claimed = [row["order_id"] for row in self.orders if row["status"] == 3]
            self.orders = [row for row in self.orders if row["status"] != 3]
            return {"flag": 1, "msg": "", "order_list": [{"order_id": ident} for ident in claimed]}
        return super().send(command, values, **options)


class DailyClaimIntegrationTests(unittest.TestCase):
    flow = BudgetTests.DailyDeficitTests.flow

    def test_actual_main_daily_button_keeps_claim_check_after_finished_dispatch(self):
        receipt = json.loads((Path(__file__).resolve().parents[1] /
                             "reports/python-daily-dispatch-tail-main14-20261028.json"
                             ).read_text(encoding="utf-8"))
        for key in ("complete", "workflowOk", "workerFinished", "protectedFilesUnchanged",
                    "manualSelectionUnchanged", "dailyOutcomeVerified"):
            self.assertTrue(receipt[key], key)
        phase = next(row for row in receipt["tasks"] if row.get("key") == "dispatch")
        self.assertEqual((phase["done"], phase["phase"]), (0, "daily_rewards"))
        self.assertTrue(phase["ok"])
        self.assertEqual([row["cmd"] for row in phase["verification"] if row.get("cmd")], [23800])
        self.assertFalse(any(receipt["wireCounts"].get(str(cmd)) for cmd in (23802, 23804, 23901)))

    def test_finished_daily_collects_completed_orders_but_never_reenters_dispatch_planner(self):
        game = DailyClaimSession()
        with patch.object(D, "dispatch_run") as planner:
            result, _ = self.flow(game)
        self.assertTrue(result.ok, result.detail)
        planner.assert_not_called()
        row = next(row for row in result.replies if row.get("key") == "dispatch")
        self.assertEqual((row["done"], row["phase"]), (2, "daily_rewards"))
        self.assertEqual(game.commands().count(23806), 1)
        self.assertFalse({23802, 23804, 11000, 13018} & set(game.commands()))

    def test_saved_zero_claim_opt_out_master_preview_and_unselected_never_claim(self):
        for params, keys in (({"dispatch": {"max_orders": 0}}, None),
                             ({"dispatch": {"claim_first": False}}, None),
                             ({"actchain": {"dry_run": True}}, None),
                             ({"actchain": {"do_gameplay": False}}, None), ({}, [])):
            game = DailyClaimSession()
            self.flow(game, params=params, keys=keys)
            self.assertNotIn(23800, game.commands())
            self.assertNotIn(23806, game.commands())

    def test_task_preview_preserves_ready_rewards_and_explicit_claim_mode_overrides_send_zero(self):
        game = DailyClaimSession()
        self.flow(game, params={"dispatch": {"dry_run": True}})
        self.assertEqual(game.commands().count(23800), 1)
        self.assertNotIn(23806, game.commands())
        game = DailyClaimSession()
        result, _ = self.flow(game, params={"dispatch": {"claim_only": True, "max_orders": 0}})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(game.commands().count(23806), 1)


class DispatchClaimGuardTests(unittest.TestCase):
    def setUp(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from run_login_rewards_session import DispatchClaimGuard
        self.game, self.guard = ClaimGame(), DispatchClaimGuard(True, 5)

    def test_only_fresh_completed_batch_once_and_no_spending_or_new_orders(self):
        self.guard.check(self.game.cli, 23806, b"")
        self.assertEqual(self.guard.sent, {(23806, (1, 2))})
        with self.assertRaises(PermissionError):
            self.guard.check(self.game.cli, 23806, b"")
        for command in (23802, 23803, 23804, 13018):
            with self.assertRaises(PermissionError):
                self.guard.check(self.game.cli, command, b"")

    def test_preview_zero_empty_body_and_latest_corrupt_state_cannot_claim(self):
        for maximum, execute, body in ((0, True, b""), (5, False, b""), (5, True, b"\0")):
            self.guard.maximum, self.guard.execute = maximum, execute
            with self.assertRaises(PermissionError):
                self.guard.check(self.game.cli, 23806, body)
        self.setUp()
        self.game.cli.frames.append((23800, None))
        with self.assertRaises(ValueError):
            self.guard.check(self.game.cli, 23806, b"")


class DispatchClaimMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_normal_claim_only_worker_keeps_session_selection_and_restores_controls(self):
        game = ClaimGame()
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        results = []
        before = self.window.checked_keys()
        params = deepcopy(self.window.params)
        params["dispatch"] = {"claim_only": True, "max_orders": 0, "dry_run": False}
        self.window.task_batch_finished.connect(lambda mode, rows: results.append(rows))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["dispatch"], action="run", params=params))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(results[0]["dispatch"].ok)
        self.assertEqual(results[0]["dispatch"].done, 2)
        self.assertEqual(self.window.checked_keys(), before)
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())
        self.bot.close.assert_not_called()


if __name__ == "__main__":
    unittest.main()
